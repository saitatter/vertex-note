// SPDX-License-Identifier: AGPL-3.0-or-later

use std::fs::File;
use std::io::{Cursor, ErrorKind};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

use crate::AudioError;

/// Where a recording is.
#[derive(Clone, Debug)]
pub enum Source {
    File(PathBuf),
    /// Part of a document.
    Memory(Arc<Vec<u8>>),
}

struct Shared(Arc<Vec<u8>>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// Reads a recording piece by piece.
pub struct Decoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track: u32,
    base: TimeBase,
    /// Everything before this is skipped.
    wanted: u64,
    pub rate: u32,
    pub channels: usize,
    pub length: Option<Duration>,
}

fn duration(base: TimeBase, timestamp: u64) -> Duration {
    let time = base.calc_time(timestamp);
    Duration::from_secs(time.seconds) + Duration::from_secs_f64(time.frac)
}

impl Decoder {
    pub fn open(source: &Source) -> Result<Self, AudioError> {
        let source: Box<dyn MediaSource> = match source {
            Source::File(path) => Box::new(File::open(path)?),
            Source::Memory(data) => Box::new(Cursor::new(Shared(data.clone()))),
        };
        let stream = MediaSourceStream::new(source, Default::default());
        let options = FormatOptions {
            enable_gapless: true,
            ..FormatOptions::default()
        };
        let probe = symphonia::default::get_probe();
        let metadata = MetadataOptions::default();
        let format = probe
            .format(&Hint::new(), stream, &options, &metadata)?
            .format;
        let mut tracks = format.tracks().iter();
        let track = tracks.find(|track| track.codec_params.codec != CODEC_TYPE_NULL);
        let track = track.ok_or(AudioError::Empty)?;
        let parameters = &track.codec_params;
        let rate = parameters.sample_rate.ok_or(AudioError::Empty)?;
        let base = parameters.time_base.unwrap_or(TimeBase::new(1, rate));
        let codecs = symphonia::default::get_codecs();
        let decoder = codecs.make(parameters, &DecoderOptions::default())?;
        Ok(Self {
            track: track.id,
            base,
            wanted: 0,
            rate,
            channels: parameters
                .channels
                .map_or(1, |channels| channels.count())
                .max(1),
            length: parameters.n_frames.map(|frames| duration(base, frames)),
            decoder,
            format,
        })
    }

    pub fn seek(&mut self, to: Duration) -> Result<(), AudioError> {
        let time = Time::new(to.as_secs(), f64::from(to.subsec_nanos()) / 1e9);
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track),
        };
        self.wanted = self.format.seek(SeekMode::Accurate, to)?.required_ts;
        self.decoder.reset();
        Ok(())
    }

    /// The next samples, with those of all channels next to each other. `None` at the end.
    pub fn read(&mut self) -> Result<Option<Vec<f32>>, AudioError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                // Recordings that were cut off end like this as well.
                Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                Err(Error::ResetRequired) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(Error::DecodeError(_)) => continue,
                Err(error) => return Err(error.into()),
            };
            self.channels = decoded.spec().channels.count().max(1);
            let mut samples = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
            samples.copy_interleaved_ref(decoded);
            let mut samples = samples.samples().to_vec();
            if packet.ts() < self.wanted {
                let early = duration(self.base, self.wanted - packet.ts());
                let frames = (early.as_secs_f64() * f64::from(self.rate)).round() as usize;
                samples.drain(..(frames * self.channels).min(samples.len()));
            }
            if !samples.is_empty() {
                return Ok(Some(samples));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Encoder;

    const RATE: u32 = 48_000;

    /// The second half has a higher tone.
    fn recording(seconds: u32) -> Vec<u8> {
        let mut encoder = Encoder::new(vec![], RATE).unwrap();
        let samples = (0..seconds * RATE).map(|index| {
            let frequency = if index < seconds * RATE / 2 {
                200.0
            } else {
                800.0
            };
            0.5 * (std::f32::consts::TAU * frequency * index as f32 / RATE as f32).sin()
        });
        let samples: Vec<_> = samples.collect();
        // Devices deliver blocks of any size.
        samples
            .chunks(701)
            .for_each(|block| encoder.write(block).unwrap());
        encoder.finish().unwrap()
    }

    fn read_all(decoder: &mut Decoder) -> Vec<f32> {
        let mut samples = vec![];
        while let Some(block) = decoder.read().unwrap() {
            samples.extend(block);
        }
        samples
    }

    /// Waves per second.
    fn frequency(samples: &[f32]) -> f32 {
        let rising = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
        rising.count() as f32 * RATE as f32 / samples.len() as f32
    }

    #[test]
    fn recordings_can_be_read_from_anywhere() {
        let data = Arc::new(recording(2));
        assert!(data.starts_with(b"OggS") && data.len() < 60_000);
        let mut decoder = Decoder::open(&Source::Memory(data)).unwrap();
        assert_eq!((decoder.rate, decoder.channels), (RATE, 1));
        let samples = read_all(&mut decoder);
        assert!(
            samples.len().abs_diff(2 * RATE as usize) < 2048,
            "{}",
            samples.len()
        );
        assert!((frequency(&samples[4800..43_200]) - 200.0).abs() < 10.0);

        decoder.seek(Duration::from_millis(1500)).unwrap();
        let rest = read_all(&mut decoder);
        assert!(
            rest.len().abs_diff(RATE as usize / 2) < 2048,
            "{}",
            rest.len()
        );
        assert!((frequency(&rest) - 800.0).abs() < 20.0);
    }

    #[test]
    fn interrupted_recordings_stay_readable() {
        let mut data = recording(20);
        data.truncate(data.len() / 2);
        let mut decoder = Decoder::open(&Source::Memory(Arc::new(data))).unwrap();
        assert!(read_all(&mut decoder).len() > 5 * RATE as usize);
        assert!(Decoder::open(&Source::Memory(Arc::new(vec![1; 100]))).is_err());
    }
}
