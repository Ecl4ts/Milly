//! The Opus encoder that turns PCM audio into what Discord plays.
//!
//! libopus is compiled into the program with the `voice` feature, so there is nothing to load. You only
//! need this module to encode audio yourself; [`VoiceClient::play`](crate::VoiceClient::play) does it for
//! you.

use std::fmt;

use crate::errors::{Error, Result};

/// What kind of audio the encoder should be good at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Application {
    /// Sounds as close to the original as possible. The default.
    #[default]
    Audio,
    /// Makes speech easier to understand.
    Voip,
    /// Adds the least delay.
    LowDelay,
}

/// The range of frequencies that is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Bandwidth {
    /// Up to 4 kHz.
    Narrow,
    /// Up to 6 kHz.
    Medium,
    /// Up to 8 kHz.
    Wide,
    /// Up to 12 kHz.
    Superwide,
    /// Up to 20 kHz. The default.
    #[default]
    Full,
}

/// A hint about what the audio contains.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SignalType {
    /// Let the encoder find out. The default.
    #[default]
    Auto,
    /// Speech.
    Voice,
    /// Music.
    Music,
}

/// An error from libopus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpusError {
    /// The error code that libopus returned.
    pub code: i32,
    message: &'static str,
}

impl fmt::Display for OpusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for OpusError {}

impl From<opus::Error> for OpusError {
    fn from(error: opus::Error) -> Self {
        OpusError { code: error.code() as i32, message: error.description() }
    }
}

/// Encodes 48 kHz stereo PCM audio to Opus.
///
/// ```
/// use discord::opus::{Application, Encoder};
///
/// # fn main() -> discord::Result<()> {
/// let mut encoder = Encoder::new(Application::Audio)?;
/// let packet = encoder.encode(&[0; Encoder::FRAME_SIZE], Encoder::SAMPLES_PER_FRAME)?;
/// assert!(!packet.is_empty());
/// # Ok(())
/// # }
/// ```
pub struct Encoder {
    encoder: opus::Encoder,
    samples: Vec<i16>,
}

impl fmt::Debug for Encoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Encoder").finish_non_exhaustive()
    }
}

impl Encoder {
    /// Samples per second.
    pub const SAMPLING_RATE: usize = 48000;
    /// The number of channels.
    pub const CHANNELS: usize = 2;
    /// The length of a frame in milliseconds.
    pub const FRAME_LENGTH: usize = 20;
    /// The size of a sample for all channels in bytes.
    pub const SAMPLE_SIZE: usize = 2 * Self::CHANNELS;
    /// Samples in a frame.
    pub const SAMPLES_PER_FRAME: usize = Self::SAMPLING_RATE / 1000 * Self::FRAME_LENGTH;
    /// The size of a frame in bytes.
    pub const FRAME_SIZE: usize = Self::SAMPLES_PER_FRAME * Self::SAMPLE_SIZE;

    /// Creates an encoder with discord.py's settings: 128 kbps, error correction for 15% lost packets, full
    /// bandwidth.
    pub fn new(application: Application) -> Result<Self> {
        let mode = match application {
            Application::Audio => opus::Application::Audio,
            Application::Voip => opus::Application::Voip,
            Application::LowDelay => opus::Application::LowDelay,
        };
        let encoder = opus::Encoder::new(Self::SAMPLING_RATE as u32, opus::Channels::Stereo, mode);
        let mut encoder = Encoder { encoder: encoder.map_err(OpusError::from)?, samples: Vec::new() };
        encoder.set_bitrate(128)?;
        encoder.set_fec(true)?;
        encoder.set_expected_packet_loss_percent(0.15)?;
        encoder.set_bandwidth(Bandwidth::Full)?;
        encoder.set_signal_type(SignalType::Auto)?;
        Ok(encoder)
    }

    /// The version of libopus.
    pub fn get_opus_version() -> &'static str {
        opus::version()
    }

    /// Sets the bitrate in kbps. It is limited to 16 to 512; the return value is the one that was used.
    pub fn set_bitrate(&mut self, kbps: u32) -> Result<u32> {
        let kbps = kbps.clamp(16, 512);
        let bits = opus::Bitrate::Bits(kbps as i32 * 1024);
        self.encoder.set_bitrate(bits).map_err(OpusError::from)?;
        Ok(kbps)
    }

    /// Sets the range of frequencies that is kept.
    pub fn set_bandwidth(&mut self, bandwidth: Bandwidth) -> Result<()> {
        let bandwidth = match bandwidth {
            Bandwidth::Narrow => opus::Bandwidth::Narrowband,
            Bandwidth::Medium => opus::Bandwidth::Mediumband,
            Bandwidth::Wide => opus::Bandwidth::Wideband,
            Bandwidth::Superwide => opus::Bandwidth::Superwideband,
            Bandwidth::Full => opus::Bandwidth::Fullband,
        };
        Ok(self.encoder.set_bandwidth(bandwidth).map_err(OpusError::from)?)
    }

    /// Tells the encoder what the audio contains.
    pub fn set_signal_type(&mut self, signal_type: SignalType) -> Result<()> {
        let signal = match signal_type {
            SignalType::Auto => opus::Signal::Auto,
            SignalType::Voice => opus::Signal::Voice,
            SignalType::Music => opus::Signal::Music,
        };
        Ok(self.encoder.set_signal(signal).map_err(OpusError::from)?)
    }

    /// Turns forward error correction on or off. It hides lost packets at the cost of some quality.
    pub fn set_fec(&mut self, enabled: bool) -> Result<()> {
        Ok(self.encoder.set_inband_fec(enabled).map_err(OpusError::from)?)
    }

    /// Sets how many packets are expected to get lost, from 0 to 1.
    pub fn set_expected_packet_loss_percent(&mut self, percentage: f64) -> Result<()> {
        let percentage = (percentage * 100.0).clamp(0.0, 100.0) as i32;
        Ok(self.encoder.set_packet_loss_perc(percentage).map_err(OpusError::from)?)
    }

    /// Encodes `frame_size` samples of signed 16-bit little-endian stereo PCM.
    pub fn encode(&mut self, pcm: &[u8], frame_size: usize) -> Result<Vec<u8>> {
        let size = frame_size * Self::SAMPLE_SIZE;
        let pcm = pcm.get(..size).ok_or_else(|| {
            Error::value(format!("{frame_size} samples need {size} bytes of PCM, not {}", pcm.len()))
        })?;
        self.samples.clear();
        self.samples.extend(pcm.as_chunks::<2>().0.iter().map(|sample| i16::from_le_bytes(*sample)));
        // The largest packet that libopus recommends room for.
        Ok(self.encoder.encode_vec(&self.samples, 4000).map_err(OpusError::from)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_settings_and_errors() {
        let mut encoder = Encoder::new(Application::Voip).unwrap();
        assert_eq!(encoder.set_bitrate(4).unwrap(), 16);
        assert_eq!(encoder.set_bitrate(9999).unwrap(), 512);
        encoder.set_bandwidth(Bandwidth::Wide).unwrap();
        encoder.set_signal_type(SignalType::Voice).unwrap();
        encoder.set_fec(false).unwrap();
        encoder.set_expected_packet_loss_percent(7.0).unwrap();
        let silence = vec![0; Encoder::FRAME_SIZE];
        let packet = encoder.encode(&silence, Encoder::SAMPLES_PER_FRAME).unwrap();
        let mut decoder = opus::Decoder::new(48000, opus::Channels::Stereo).unwrap();
        assert_eq!(decoder.decode(&packet, &mut [0i16; 1920], false).unwrap(), Encoder::SAMPLES_PER_FRAME);
        assert!(Encoder::get_opus_version().contains("opus"), "{}", Encoder::get_opus_version());

        // 7 samples is not a length that Opus has.
        let error = encoder.encode(&silence, 7).unwrap_err();
        let error = error.downcast_ref::<OpusError>().unwrap();
        assert_eq!((error.code, error.to_string().as_str()), (-1, "invalid argument"));
        assert!(matches!(encoder.encode(&silence[1..], 960), Err(Error::ValueError(_))));
    }
}
