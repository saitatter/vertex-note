// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io::Write;
use std::num::{NonZeroU8, NonZeroU32};

use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoder, VorbisEncoderBuilder};

use crate::AudioError;

/// Quality of the compression, from -0.1 to 1. Speech stays clear at around 80 kbit/s.
const QUALITY: f32 = 0.4;
const BLOCK: usize = 1024;

/// Writes Ogg Vorbis with a single channel, like the recordings of Xournal++.
pub struct Encoder<W: Write> {
    encoder: VorbisEncoder<W>,
}

impl<W: Write> Encoder<W> {
    /// `rate` is the number of samples per second.
    pub fn new(target: W, rate: u32) -> Result<Self, AudioError> {
        let rate = NonZeroU32::new(rate).ok_or(AudioError::Empty)?;
        let mut builder = VorbisEncoderBuilder::new(rate, NonZeroU8::MIN, target)?;
        builder.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
            target_quality: QUALITY,
        });
        Ok(Self {
            encoder: builder.build()?,
        })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<(), AudioError> {
        for block in samples.chunks(BLOCK) {
            self.encoder.encode_audio_block([block])?;
        }
        Ok(())
    }

    pub fn finish(self) -> Result<W, AudioError> {
        Ok(self.encoder.finish()?)
    }
}
