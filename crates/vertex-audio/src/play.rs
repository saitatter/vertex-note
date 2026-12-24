// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, SizedSample, Stream, StreamConfig};

use crate::{AudioError, Decoder, Source, with_sample_type};

/// How much is decoded ahead.
const AHEAD: Duration = Duration::from_millis(500);

/// Changes the number of samples per second and the number of channels.
struct Converter {
    from: (f64, usize),
    to: (f64, usize),
    /// Position in the next block, in its frames. Below zero, `last` is needed.
    position: f64,
    last: Vec<f32>,
}

impl Converter {
    fn new(from: (u32, usize), to: (u32, usize)) -> Self {
        Self {
            from: (f64::from(from.0), from.1),
            to: (f64::from(to.0), to.1),
            position: 0.0,
            last: vec![0.0; from.1],
        }
    }

    fn convert(&mut self, samples: &[f32]) -> Vec<f32> {
        let channels = self.from.1;
        let frames = samples.len() / channels;
        let step = self.from.0 / self.to.0;
        let mut converted = vec![];
        if frames == 0 {
            return converted;
        }
        while self.position <= (frames - 1) as f64 {
            let before = self.position.floor();
            let fraction = (self.position - before) as f32;
            let at = |frame: f64, channel: usize| match frame {
                frame if frame < 0.0 => self.last[channel],
                frame => samples[(frame as usize).min(frames - 1) * channels + channel],
            };
            let value = |channel: usize| {
                let (a, b) = (at(before, channel), at(before + 1.0, channel));
                a + (b - a) * fraction
            };
            for channel in 0..self.to.1 {
                converted.push(if self.to.1 == 1 {
                    (0..channels).map(value).sum::<f32>() / channels as f32
                } else if channels == 1 {
                    value(0)
                } else if channel < channels {
                    value(channel)
                } else {
                    0.0
                });
            }
            self.position += step;
        }
        self.position -= frames as f64;
        self.last = samples[(frames - 1) * channels..frames * channels].to_vec();
        converted
    }
}

#[derive(Default)]
struct State {
    queue: VecDeque<f32>,
    /// Where the first sample of the queue belongs.
    position: Duration,
    seek: Option<Duration>,
    paused: bool,
    /// Everything is decoded.
    complete: bool,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Fills the queue until the player is dropped.
fn decode(mut decoder: Decoder, to: (u32, usize), shared: &Shared) {
    let capacity = (AHEAD.as_secs_f64() * f64::from(to.0)) as usize * to.1;
    let mut converter = None;
    loop {
        let mut state = shared.lock();
        while !state.closed
            && state.seek.is_none()
            && (state.complete || state.queue.len() >= capacity)
        {
            state = shared
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if state.closed {
            return;
        }
        if let Some(position) = state.seek.take() {
            state.queue.clear();
            state.position = position;
            state.complete = decoder.seek(position).is_err();
            converter = None;
            continue;
        }
        drop(state);
        let samples = decoder.read().ok().flatten();
        let samples = samples.map(|samples| {
            let from = (decoder.rate, decoder.channels);
            let converter = converter.get_or_insert_with(|| Converter::new(from, to));
            converter.convert(&samples)
        });
        let mut state = shared.lock();
        // Otherwise, the samples are from before the new position.
        if state.seek.is_none() {
            match samples {
                Some(samples) => state.queue.extend(samples),
                None => state.complete = true,
            }
        }
    }
}

/// Moves samples from the queue to the device.
fn fill<T: SizedSample + FromSample<f32>>(
    target: &mut [T],
    (rate, channels): (u32, usize),
    shared: &Shared,
) {
    let mut state = shared.lock();
    let count = if state.paused || state.seek.is_some() {
        0
    } else {
        target.len().min(state.queue.len())
    };
    let (sound, silence) = target.split_at_mut(count);
    for (to, sample) in sound.iter_mut().zip(state.queue.drain(..count)) {
        *to = T::from_sample(sample);
    }
    silence.fill(T::EQUILIBRIUM);
    state.position += Duration::from_secs_f64((count / channels) as f64 / f64::from(rate));
    drop(state);
    shared.changed.notify_all();
}

fn play<T: SizedSample + FromSample<f32> + Send + 'static>(
    device: &Device,
    config: StreamConfig,
    shared: Arc<Shared>,
) -> Result<Stream, cpal::Error> {
    let format = (config.sample_rate, usize::from(config.channels));
    device.build_output_stream(
        config,
        move |target: &mut [T], _: &_| fill(target, format, &shared),
        |_| {},
        None,
    )
}

/// Plays until it is dropped.
pub struct Player {
    _stream: Stream,
    shared: Arc<Shared>,
    pub length: Option<Duration>,
}

impl Player {
    pub fn start(source: &Source, position: Duration) -> Result<Self, AudioError> {
        let decoder = Decoder::open(source)?;
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or(AudioError::NoOutput)?;
        let format = device.default_output_config()?;
        let to = (format.sample_rate(), usize::from(format.channels()));
        let shared = Arc::new(Shared::default());
        shared.lock().seek = Some(position);
        let sample_format = format.sample_format();
        let playing = shared.clone();
        let stream = with_sample_type!(sample_format, play(&device, format.into(), playing))?;
        stream.play()?;
        let length = decoder.length;
        let decoding = shared.clone();
        std::thread::spawn(move || decode(decoder, to, &decoding));
        Ok(Self {
            _stream: stream,
            shared,
            length,
        })
    }

    pub fn position(&self) -> Duration {
        let state = self.shared.lock();
        state.seek.unwrap_or(state.position)
    }

    pub fn is_paused(&self) -> bool {
        self.shared.lock().paused
    }

    pub fn pause(&self, paused: bool) {
        self.shared.lock().paused = paused;
    }

    pub fn seek(&self, position: Duration) {
        let position = self.length.map_or(position, |length| position.min(length));
        self.shared.lock().seek = Some(position);
        self.shared.changed.notify_all();
    }

    pub fn is_finished(&self) -> bool {
        let state = self.shared.lock();
        state.complete && state.queue.is_empty() && state.seek.is_none()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Encoder;

    #[test]
    fn sound_is_converted_without_gaps() {
        let mut converter = Converter::new((24_000, 1), (48_000, 2));
        let samples: Vec<_> = (0..240).map(|index| index as f32).collect();
        let mut converted = vec![];
        for block in samples.chunks(7) {
            converted.extend(converter.convert(block));
        }
        assert!(converted.len().abs_diff(960) <= 4);
        for (index, frame) in converted.chunks(2).enumerate() {
            assert!((frame[0] - index as f32 / 2.0).abs() < 1e-3 && frame[0] == frame[1]);
        }
        let mut converter = Converter::new((48_000, 2), (48_000, 1));
        assert_eq!(converter.convert(&[1.0, 0.0, 0.5, 0.5]), [0.5, 0.5]);
    }

    /// Does what a device does, without one.
    #[test]
    fn playing_seeking_and_pausing() {
        let mut encoder = Encoder::new(vec![], 48_000).unwrap();
        encoder.write(&vec![0.25; 96_000]).unwrap();
        let data = Arc::new(encoder.finish().unwrap());
        let decoder = Decoder::open(&Source::Memory(data)).unwrap();
        let shared = Arc::new(Shared::default());
        shared.lock().seek = Some(Duration::from_secs(1));
        let decoding = shared.clone();
        let thread = std::thread::spawn(move || decode(decoder, (48_000, 1), &decoding));

        let mut heard = 0;
        let mut block = [0.0_f32; 480];
        let finished = |shared: &Shared| {
            let state = shared.lock();
            state.complete && state.queue.is_empty() && state.seek.is_none()
        };
        while !finished(&shared) {
            fill(&mut block, (48_000, 1), &shared);
            heard += block.iter().filter(|sample| **sample > 0.1).count();
        }
        assert!(heard.abs_diff(48_000) < 2048, "{heard}");
        let end = shared.lock().position.as_secs_f64();
        assert!((end - 2.0).abs() < 0.05, "{end}");

        // Goes on after the end.
        {
            let mut state = shared.lock();
            (state.seek, state.paused) = (Some(Duration::ZERO), true);
        }
        shared.changed.notify_all();
        while shared.lock().queue.is_empty() {
            std::thread::yield_now();
        }
        fill(&mut block, (48_000, 1), &shared);
        assert!(block.iter().all(|sample| *sample == 0.0));
        assert_eq!(shared.lock().position, Duration::ZERO);
        shared.lock().paused = false;
        fill(&mut block, (48_000, 1), &shared);
        assert!(block.iter().any(|sample| *sample > 0.1));

        shared.lock().closed = true;
        shared.changed.notify_all();
        thread.join().unwrap();
    }
}
