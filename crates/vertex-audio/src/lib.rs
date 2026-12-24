// SPDX-License-Identifier: AGPL-3.0-or-later
//! Recording and playing. Nothing here waits for a device while it holds a lock.

mod decode;
mod encode;
mod play;
mod record;

use thiserror::Error;

pub use decode::{Decoder, Source};
pub use encode::Encoder;
pub use play::Player;
pub use record::Recorder;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("there is no microphone")]
    NoInput,
    #[error("there is no device that plays sound")]
    NoOutput,
    #[error("the device does not work: {0}")]
    Device(#[from] cpal::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("the sound cannot be compressed: {0}")]
    Encode(#[from] vorbis_rs::VorbisError),
    #[error("the recording cannot be read: {0}")]
    Decode(#[from] symphonia::core::errors::Error),
    #[error("the recording is empty")]
    Empty,
}

/// Runs a generic function with the sample type of a device.
macro_rules! with_sample_type {
    ($format:expr, $function:ident($($argument:expr),*)) => {
        match $format {
            cpal::SampleFormat::I8 => $function::<i8>($($argument),*),
            cpal::SampleFormat::I16 => $function::<i16>($($argument),*),
            cpal::SampleFormat::I24 => $function::<cpal::I24>($($argument),*),
            cpal::SampleFormat::I32 => $function::<i32>($($argument),*),
            cpal::SampleFormat::U8 => $function::<u8>($($argument),*),
            cpal::SampleFormat::U16 => $function::<u16>($($argument),*),
            cpal::SampleFormat::F64 => $function::<f64>($($argument),*),
            _ => $function::<f32>($($argument),*),
        }
    };
}
pub(crate) use with_sample_type;
