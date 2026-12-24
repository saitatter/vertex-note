// SPDX-License-Identifier: AGPL-3.0-or-later

use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SizedSample, Stream, StreamConfig};

use crate::{AudioError, Encoder, with_sample_type};

/// Records until it is finished or dropped.
pub struct Recorder {
    stream: Option<Stream>,
    writer: Option<JoinHandle<Result<(), AudioError>>>,
    pub started: Instant,
}

/// The mean of all channels.
fn mix<T: Sample>(samples: &[T], channels: usize) -> Vec<f32>
where
    f32: FromSample<T>,
{
    let frames = samples.chunks_exact(channels.max(1));
    let mixed = frames.map(|frame| {
        let sum: f32 = frame.iter().map(|sample| sample.to_sample::<f32>()).sum();
        sum / frame.len() as f32
    });
    mixed.collect()
}

fn listen<T: SizedSample + Send + 'static>(
    device: &Device,
    config: StreamConfig,
    sender: Sender<Vec<f32>>,
) -> Result<Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    device.build_input_stream(
        config,
        move |samples: &[T], _: &_| {
            let _ = sender.send(mix(samples, channels));
        },
        // What was recorded so far is kept.
        |_| {},
        None,
    )
}

fn write(target: impl Write, rate: u32, blocks: &Receiver<Vec<f32>>) -> Result<(), AudioError> {
    let mut encoder = Encoder::new(target, rate)?;
    for block in blocks {
        encoder.write(&block)?;
    }
    encoder.finish()?.flush()?;
    Ok(())
}

impl Recorder {
    /// Records to a new file, which must not exist yet.
    pub fn start(path: &Path) -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or(AudioError::NoInput)?;
        let format = device.default_input_config()?;
        let (sender, blocks) = channel();
        let (rate, sample_format) = (format.sample_rate(), format.sample_format());
        let stream = with_sample_type!(sample_format, listen(&device, format.into(), sender))?;
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        let writer = std::thread::spawn(move || write(BufWriter::new(file), rate, &blocks));
        let mut recorder = Self {
            stream: Some(stream),
            writer: Some(writer),
            started: Instant::now(),
        };
        if let Some(stream) = &recorder.stream {
            stream.play()?;
        }
        recorder.started = Instant::now();
        Ok(recorder)
    }

    /// Returns once the file is complete.
    pub fn finish(mut self) -> Result<(), AudioError> {
        self.close()
    }

    fn close(&mut self) -> Result<(), AudioError> {
        // Without the stream, there is nothing more to write.
        self.stream = None;
        match self.writer.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            _ => Ok(()),
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_mixed() {
        assert_eq!(mix(&[0.5_f32, -0.5, 1.0, 0.0], 2), [0.0, 0.5]);
        assert_eq!(mix(&[i16::MAX, 0], 1).len(), 2);
    }

    #[test]
    fn blocks_become_a_recording() {
        let (sender, blocks) = channel();
        (0..20).for_each(|_| sender.send(vec![0.1; 441]).unwrap());
        drop(sender);
        let mut target = vec![];
        write(&mut target, 44_100, &blocks).unwrap();
        assert!(target.starts_with(b"OggS"));
    }
}
