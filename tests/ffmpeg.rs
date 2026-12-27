//! The audio sources that run FFmpeg, with a small program in its place, and the Opus encoder.

use std::io::{self, Write};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};

use discord::opus::{Application, Bandwidth, Encoder, OpusError, SignalType};
use discord::{AudioSource, FFmpegAudio, FFmpegInput, FFmpegOpusAudio, FFmpegPCMAudio, FFmpegProcessError};
use discord::{PCMVolumeTransformer, ProbeMethod, Result};

static FFMPEG: LazyLock<String> = LazyLock::new(|| {
    let path = format!("{}/ffmpeg{}", env!("CARGO_TARGET_TMPDIR"), std::env::consts::EXE_SUFFIX);
    let rustc = Command::new("rustc").args(["tests/common/fake_ffmpeg.rs", "-o", &path]).status();
    assert!(rustc.unwrap().success());
    path
});

fn pipe(data: &[u8]) -> FFmpegInput {
    FFmpegInput::Pipe(Box::new(io::Cursor::new(data.to_vec())))
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(data)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn pcm_from_ffmpeg() {
    let mut source = FFmpegPCMAudio::new(pipe(&[7; Encoder::FRAME_SIZE * 2 + 5])).executable(&*FFMPEG);
    assert!(!source.is_opus());
    assert_eq!(source.read().unwrap(), [7; Encoder::FRAME_SIZE]);
    assert_eq!(source.read().unwrap(), [7; Encoder::FRAME_SIZE]);
    assert!(source.read().unwrap().is_empty());
    source.cleanup();
}

#[test]
fn opus_from_ffmpeg() {
    let source = FFmpegOpusAudio::new("song.mp3").executable(&*FFMPEG);
    let mut source = source.bitrate(96).before_options("-ss 5").options("-filter:a 'volume=0.5, atempo=2'");
    assert!(source.is_opus());
    let arguments = String::from_utf8(source.read().unwrap()).unwrap();
    let expected = "-ss 5 -i song.mp3 -map_metadata -1 -f opus -c:a libopus -b:a 96k -fec true -packet_loss 15 \
                    -ar 48000 -ac 2 -loglevel warning -blocksize 8192 -filter:a volume=0.5, atempo=2 pipe:1";
    assert_eq!(arguments, expected);
    assert!(source.read().unwrap().is_empty());
}

#[test]
fn a_failing_ffmpeg_is_an_error() {
    let log = Log::default();
    let mut source = FFmpegPCMAudio::new("broken").executable(&*FFMPEG).stderr(log.clone());
    let error = source.read().unwrap_err();
    assert!(error.downcast_ref::<FFmpegProcessError>().is_some(), "{error:?}");
    source.cleanup();
    drop(source);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while log.0.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(String::from_utf8_lossy(&log.0.lock().unwrap()).starts_with("broken: No such file"));

    let mut process = FFmpegAudio::new(&FFMPEG, &["-i".into(), "-".into()], None, None).unwrap();
    process.cleanup();
    process.cleanup();
}

#[tokio::test]
async fn probing_a_source() {
    // Like in discord.py, a probed bitrate is never below 512.
    let probe = |source: &str| FFmpegOpusAudio::probe(source).executable(&*FFMPEG);
    assert_eq!(probe("song.webm").await.unwrap(), (Some("opus".into()), Some(512)));
    // The native probe can't read this one, so the fallback is used.
    assert_eq!(probe("other.ogg").await.unwrap(), (Some("vorbis".into()), Some(512)));
    let fallback = probe("song.webm").method(ProbeMethod::Fallback);
    assert_eq!(fallback.await.unwrap(), (Some("vorbis".into()), Some(512)));

    let mut source = FFmpegOpusAudio::from_probe("song.webm").executable(&*FFMPEG).await.unwrap();
    assert!(String::from_utf8(source.read().unwrap()).unwrap().contains("-c:a copy -b:a 512k"));
    let custom = |_: &str, _: &str| -> Result<(Option<String>, Option<u32>)> { Ok((None, Some(64))) };
    let source = FFmpegOpusAudio::from_probe("song.webm").method(custom).executable(&*FFMPEG);
    assert!(
        String::from_utf8(source.await.unwrap().read().unwrap()).unwrap().contains("-c:a libopus -b:a 64k")
    );
}

struct Cleaned(Arc<Mutex<u32>>);

impl AudioSource for Cleaned {
    fn read(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn cleanup(&mut self) {
        *self.0.lock().unwrap() += 1;
    }
}

#[test]
fn a_volume_transformer_cleans_up_its_source() {
    let cleaned = Arc::new(Mutex::new(0));
    PCMVolumeTransformer::new(Cleaned(cleaned.clone()), 1.0).unwrap().cleanup();
    assert_eq!(*cleaned.lock().unwrap(), 1);
}

#[test]
fn encoder_settings() {
    assert!(Encoder::get_opus_version().contains("libopus"));
    let mut encoder = Encoder::new(Application::Audio).unwrap();
    // Noise, because the length of an encoded frame then follows the bitrate.
    let mut seed = 1_u32;
    let noise: Vec<u8> = std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    })
    .take(Encoder::FRAME_SIZE)
    .collect();
    encoder.set_bandwidth(Bandwidth::Full).unwrap();
    encoder.set_signal_type(SignalType::Music).unwrap();
    encoder.set_fec(true).unwrap();
    encoder.set_expected_packet_loss_percent(0.15).unwrap();
    let mut length = |kbps| {
        assert_eq!(encoder.set_bitrate(kbps).unwrap(), kbps);
        (0..5).map(|_| encoder.encode(&noise, Encoder::SAMPLES_PER_FRAME).unwrap().len()).sum::<usize>()
    };
    let (low, high) = (length(16), length(256));
    assert!(low * 4 < high, "{low} {high}");
    let error = encoder.encode(&noise, 7).unwrap_err();
    assert_eq!(error.downcast_ref::<OpusError>().unwrap().code, -1);
}
