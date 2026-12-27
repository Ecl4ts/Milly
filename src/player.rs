//! Audio sources, and the thread that plays them.

use std::any::Any;
use std::collections::VecDeque;
use std::fmt;
use std::io::{self, BufReader, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex as StdMutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::enums::SpeakingState;
use crate::errors::{Error, FFmpegProcessError, Result};
use crate::events::panic_error;
use crate::internal::Mutex;
use crate::oggparse::OggStream;
use crate::opus::Encoder;
use crate::voice_client::VoiceClient;

const BLOCKSIZE: usize = 8192;
/// An Opus frame of silence. Without a few of these the last sound would be stretched.
const OPUS_SILENCE: [u8; 3] = [0xF8, 0xFF, 0xFE];
const DELAY: Duration = Duration::from_millis(Encoder::FRAME_LENGTH as u64);

/// Something that can be played with [`VoiceClient::play`](crate::VoiceClient::play).
///
/// Reading happens on a thread of its own, so it may block.
///
/// ```
/// use discord::opus::Encoder;
/// use discord::{AudioSource, Result};
///
/// /// A second of noise.
/// struct Noise {
///     frames: usize,
/// }
///
/// impl AudioSource for Noise {
///     fn read(&mut self) -> Result<Vec<u8>> {
///         self.frames += 1;
///         let length = if self.frames > 50 { 0 } else { Encoder::FRAME_SIZE };
///         Ok((0..length).map(|i| (i * 7919) as u8).collect())
///     }
/// }
/// ```
pub trait AudioSource: Any + Send {
    /// Reads 20 ms of audio: 3840 bytes of 48 kHz stereo 16-bit little-endian PCM, or one Opus packet if
    /// [`is_opus`](Self::is_opus) is true. An empty `Vec` means that the audio has ended.
    fn read(&mut self) -> Result<Vec<u8>>;

    /// Whether the audio is already encoded with Opus.
    fn is_opus(&self) -> bool {
        false
    }

    /// Called by [`VoiceClient::play`](crate::VoiceClient::play) before anything is read, so that a source
    /// that cannot start is reported there. discord.py does this in the constructor.
    fn start(&mut self) -> Result<()> {
        Ok(())
    }

    /// Called when the source is done playing, to free what it uses.
    fn cleanup(&mut self) {}
}

/// A shared handle to an audio source, which lets you change it while it plays.
///
/// ```no_run
/// use discord::{PCMVolumeTransformer, VoiceClient};
///
/// fn set_volume(voice: &VoiceClient, volume: f64) {
///     if let Some(source) = voice.source() {
///         source.with(|source: &mut PCMVolumeTransformer| source.set_volume(volume));
///     }
/// }
/// ```
#[derive(Clone)]
pub struct Source(Arc<Mutex<Box<dyn AudioSource>>>);

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Source(..)")
    }
}

impl Source {
    /// Wraps a source.
    pub fn new(source: impl AudioSource) -> Self {
        let mut slot = Some(source);
        match (&mut slot as &mut dyn Any).downcast_mut::<Option<Source>>().and_then(Option::take) {
            Some(shared) => shared,
            None => Source(Arc::new(Mutex::new(Box::new(slot.expect("only taken as a Source"))))),
        }
    }

    /// Runs a function on the source if it has the type that the function takes. Playback waits meanwhile.
    pub fn with<T: AudioSource, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut source = self.0.lock();
        let source: &mut dyn Any = &mut **source;
        source.downcast_mut::<T>().map(f)
    }
}

impl AudioSource for Source {
    fn read(&mut self) -> Result<Vec<u8>> {
        self.0.lock().read()
    }
    fn is_opus(&self) -> bool {
        self.0.lock().is_opus()
    }
    fn start(&mut self) -> Result<()> {
        self.0.lock().start()
    }
    fn cleanup(&mut self) {
        self.0.lock().cleanup();
    }
}

/// Reads a whole frame. Anything shorter is the end of the audio.
fn read_frame(stream: &mut impl Read) -> Result<Vec<u8>> {
    let mut frame = vec![0; Encoder::FRAME_SIZE];
    match stream.read_exact(&mut frame) {
        Ok(()) => Ok(frame),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

/// Raw 48 kHz stereo 16-bit little-endian PCM audio, for example from a file.
pub struct PCMAudio {
    /// Where the audio is read from.
    pub stream: Box<dyn Read + Send>,
}

impl fmt::Debug for PCMAudio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PCMAudio(..)")
    }
}

impl PCMAudio {
    /// Creates a source that reads from a stream.
    pub fn new(stream: impl Read + Send + 'static) -> Self {
        PCMAudio { stream: Box::new(stream) }
    }
}

impl AudioSource for PCMAudio {
    fn read(&mut self) -> Result<Vec<u8>> {
        read_frame(&mut self.stream)
    }
}

/// What FFmpeg should play: a path or URL, or a stream that is piped to it.
///
/// discord.py has a `pipe` argument to tell these apart; here the type does.
pub enum FFmpegInput {
    /// A path, a URL or anything else that `ffmpeg -i` takes.
    Path(String),
    /// Data that is written to FFmpeg's standard input.
    Pipe(Box<dyn Read + Send>),
}

impl FFmpegInput {
    /// Pipes a stream to FFmpeg, like `pipe=True`.
    pub fn pipe(stream: impl Read + Send + 'static) -> Self {
        Self::Pipe(Box::new(stream))
    }
}

impl From<&str> for FFmpegInput {
    fn from(path: &str) -> Self {
        Self::Path(path.to_owned())
    }
}
impl From<String> for FFmpegInput {
    fn from(path: String) -> Self {
        Self::Path(path)
    }
}
impl From<PathBuf> for FFmpegInput {
    fn from(path: PathBuf) -> Self {
        Self::Path(path.to_string_lossy().into_owned())
    }
}
impl From<std::fs::File> for FFmpegInput {
    fn from(file: std::fs::File) -> Self {
        Self::pipe(file)
    }
}
impl From<Vec<u8>> for FFmpegInput {
    fn from(data: Vec<u8>) -> Self {
        Self::pipe(io::Cursor::new(data))
    }
}

type LogReader = (thread::JoinHandle<()>, Arc<Mutex<VecDeque<u8>>>);

/// A running FFmpeg process whose output is read. [`FFmpegPCMAudio`] and [`FFmpegOpusAudio`] use it; you
/// can build your own [`AudioSource`] on it.
///
/// The process is stopped when this is dropped.
pub struct FFmpegAudio {
    child: Child,
    stdout: BufReader<ChildStdout>,
    /// The last output on stderr, if it is piped.
    log: Option<LogReader>,
    stopped: bool,
}

impl fmt::Debug for FFmpegAudio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FFmpegAudio").field("pid", &self.child.id()).finish_non_exhaustive()
    }
}

fn command(executable: &str) -> Command {
    let mut command = Command::new(executable);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    command.stdin(Stdio::null());
    command
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn spawn_error(executable: &str, error: &io::Error) -> Error {
    if error.kind() == io::ErrorKind::NotFound {
        Error::client(format!("{executable} was not found."))
    } else {
        Error::client(format!("Popen failed: {error}"))
    }
}

impl FFmpegAudio {
    /// Starts the process. `input` is written to its standard input, and what it writes to its standard
    /// error goes to `stderr`, or to the program's own if that is `None`.
    pub fn new(
        executable: &str,
        args: &[String],
        input: Option<Box<dyn Read + Send>>,
        stderr: Option<Box<dyn Write + Send>>,
    ) -> Result<Self> {
        log::debug!("Spawning ffmpeg process with command: {executable} {args:?}");
        let mut command = command(executable);
        command.args(args).stdout(Stdio::piped());
        if input.is_some() {
            command.stdin(Stdio::piped());
        }
        if stderr.is_some() {
            command.stderr(Stdio::piped());
        }
        let mut child = command.spawn().map_err(|error| spawn_error(executable, &error))?;
        let stdout = child.stdout.take().ok_or_else(|| Error::client("Popen failed: no output pipe"))?;
        let mut audio = FFmpegAudio {
            stdout: BufReader::with_capacity(BLOCKSIZE, stdout),
            log: None,
            stopped: false,
            child,
        };
        if let Some((input, stdin)) = input.zip(audio.child.stdin.take()) {
            thread::Builder::new().name("ffmpeg-stdin-writer".into()).spawn(|| write_input(input, stdin))?;
        }
        if let Some((mut output, mut pipe)) = stderr.zip(audio.child.stderr.take()) {
            let tail = Arc::new(Mutex::new(VecDeque::new()));
            let shared = tail.clone();
            let reader = move || {
                let mut buffer = [0; 1024];
                while let Ok(length @ 1..) = pipe.read(&mut buffer) {
                    let mut tail = shared.lock();
                    tail.extend(&buffer[..length]);
                    let excess = tail.len().saturating_sub(BLOCKSIZE);
                    tail.drain(..excess);
                    drop(tail);
                    if let Err(error) = output.write_all(&buffer[..length]) {
                        log::error!("Write error for the output of ffmpeg: {error}");
                    }
                }
            };
            let thread = thread::Builder::new().name("ffmpeg-stderr-reader".into()).spawn(reader)?;
            audio.log = Some((thread, tail));
        }
        Ok(audio)
    }

    /// Fails if the process has ended with an error. Call this when its output has ended.
    pub fn check(&mut self) -> Result<()> {
        // The output closes slightly before the process ends.
        let deadline = Instant::now() + Duration::from_secs(1);
        let status = loop {
            match self.child.try_wait()? {
                Some(status) => break status,
                None if self.stopped || Instant::now() > deadline => return Ok(()),
                None => thread::sleep(Duration::from_millis(5)),
            }
        };
        if self.stopped || status.success() {
            return Ok(());
        }
        let mut stderr = String::new();
        if let Some((thread, tail)) = self.log.take() {
            let _ = thread.join();
            stderr = String::from_utf8_lossy(tail.lock().make_contiguous()).into_owned();
        }
        let code = status.code().map_or_else(|| status.to_string(), |code| code.to_string());
        let stderr = if stderr.is_empty() { "<no stderr>" } else { &stderr };
        Err(FFmpegProcessError(format!("FFmpeg exited with code {code}. Stderr: {stderr}")).into())
    }

    /// Stops the process.
    pub fn cleanup(&mut self) {
        if std::mem::replace(&mut self.stopped, true) {
            return;
        }
        // It fails if the process has ended already.
        let _ = self.child.kill();
        match self.child.wait() {
            Ok(status) => log::debug!("ffmpeg process {} terminated with {status}.", self.child.id()),
            Err(error) => log::error!("Could not stop ffmpeg process {}: {error}", self.child.id()),
        }
    }
}

impl Read for FFmpegAudio {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stdout.read(buffer)
    }
}

impl Drop for FFmpegAudio {
    fn drop(&mut self) {
        self.cleanup();
    }
}

fn write_input(mut input: Box<dyn Read + Send>, mut stdin: ChildStdin) {
    if let Err(error) = io::copy(&mut input, &mut stdin) {
        log::debug!("Write error for ffmpeg, this is probably not a problem: {error}");
    }
}

/// Splits options the way a shell does, like Python's `shlex.split`.
fn split_options(options: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = options.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some('"'), '\\') if matches!(chars.peek(), Some('"' | '\\')) => {
                word.get_or_insert_default().extend(chars.next());
            }
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, '\\') => {
                let next = chars.next().ok_or_else(|| Error::value("No escaped character"))?;
                word.get_or_insert_default().push(next);
            }
            (None, c) if c.is_ascii_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err(Error::value("No closing quotation"));
    }
    words.extend(word);
    Ok(words)
}

/// The settings that both FFmpeg sources have.
struct Settings {
    input: Option<FFmpegInput>,
    executable: String,
    stderr: Option<Box<dyn Write + Send>>,
    before_options: String,
    options: String,
}

impl Settings {
    fn new(input: FFmpegInput) -> Self {
        Settings {
            input: Some(input),
            executable: "ffmpeg".into(),
            stderr: None,
            before_options: String::new(),
            options: String::new(),
        }
    }

    fn spawn(&mut self, output: &str) -> Result<FFmpegAudio> {
        let mut args = split_options(&self.before_options)?;
        let options = split_options(&self.options)?;
        let input = self.input.take().ok_or_else(|| Error::client("This audio source was used already."))?;
        let (path, stream) = match input {
            FFmpegInput::Path(path) => (path, None),
            FFmpegInput::Pipe(stream) => ("-".into(), Some(stream)),
        };
        args.extend(["-i".into(), path]);
        args.extend(output.split(' ').map(str::to_owned));
        args.extend(["-ar", "48000", "-ac", "2", "-loglevel", "warning", "-blocksize"].map(str::to_owned));
        args.push(BLOCKSIZE.to_string());
        args.extend(options);
        args.push("pipe:1".into());
        FFmpegAudio::new(&self.executable, &args, stream, self.stderr.take())
    }
}

macro_rules! ffmpeg_settings {
    ($name:ident) => {
        impl $name {
            /// The executable to use, `ffmpeg` by default. Never take this from user input.
            pub fn executable(mut self, executable: impl Into<String>) -> Self {
                self.settings.executable = executable.into();
                self
            }

            /// Where FFmpeg's messages go. By default that is the program's own standard error.
            pub fn stderr(mut self, stderr: impl Write + Send + 'static) -> Self {
                self.settings.stderr = Some(Box::new(stderr));
                self
            }

            /// Extra command line arguments before the `-i` flag. Never take these from user input.
            pub fn before_options(mut self, options: impl Into<String>) -> Self {
                self.settings.before_options = options.into();
                self
            }

            /// Extra command line arguments after the `-i` flag. Never take these from user input.
            pub fn options(mut self, options: impl Into<String>) -> Self {
                self.settings.options = options.into();
                self
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    };
}

/// Plays a file, URL or stream through FFmpeg, which must be installed.
///
/// If the audio is Opus already, or when nothing needs to change it (such as its volume),
/// [`FFmpegOpusAudio`] is cheaper.
///
/// The process starts when the source is played, not when it is created.
///
/// ```no_run
/// use discord::{FFmpegPCMAudio, Result, VoiceClient};
///
/// async fn play(voice: VoiceClient) -> Result<()> {
///     let source = FFmpegPCMAudio::new("song.mp3").before_options("-ss 30").options("-vn");
///     voice.play(source).await
/// }
/// ```
pub struct FFmpegPCMAudio {
    settings: Settings,
    process: Option<FFmpegAudio>,
}

ffmpeg_settings!(FFmpegPCMAudio);

impl FFmpegPCMAudio {
    /// Creates a source from a path, a URL or an [`FFmpegInput`].
    pub fn new(source: impl Into<FFmpegInput>) -> Self {
        FFmpegPCMAudio { settings: Settings::new(source.into()), process: None }
    }
}

impl AudioSource for FFmpegPCMAudio {
    fn start(&mut self) -> Result<()> {
        if self.process.is_none() {
            self.process = Some(self.settings.spawn("-f s16le")?);
        }
        Ok(())
    }

    fn read(&mut self) -> Result<Vec<u8>> {
        self.start()?;
        let Some(process) = &mut self.process else { return Ok(Vec::new()) };
        let frame = read_frame(process)?;
        if frame.is_empty() {
            process.check()?;
        }
        Ok(frame)
    }

    fn cleanup(&mut self) {
        if let Some(process) = &mut self.process {
            process.cleanup();
        }
    }
}

/// Plays a file, URL or stream through FFmpeg, which encodes it to Opus. If the audio is Opus already,
/// [`from_probe`](Self::from_probe) finds that out and plays it unchanged.
///
/// The process starts when the source is played, not when it is created.
pub struct FFmpegOpusAudio {
    settings: Settings,
    bitrate: u32,
    codec: &'static str,
    packets: Option<OggStream<FFmpegAudio>>,
}

ffmpeg_settings!(FFmpegOpusAudio);

impl FFmpegOpusAudio {
    /// Creates a source from a path, a URL or an [`FFmpegInput`].
    pub fn new(source: impl Into<FFmpegInput>) -> Self {
        let settings = Settings::new(source.into());
        FFmpegOpusAudio { settings, bitrate: 128, codec: "libopus", packets: None }
    }

    /// The bitrate in kbps, 128 by default.
    pub fn bitrate(mut self, kbps: u32) -> Self {
        self.bitrate = kbps;
        self
    }

    /// The codec of the source. If it is `opus`, `libopus` or `copy`, the audio is not encoded again.
    pub fn codec(mut self, codec: &str) -> Self {
        self.codec = if matches!(codec, "opus" | "libopus" | "copy") { "copy" } else { "libopus" };
        self
    }

    /// Finds the codec and bitrate of a path or URL, and creates a source with them.
    ///
    /// ```no_run
    /// use discord::{FFmpegOpusAudio, Result, VoiceClient};
    ///
    /// async fn play(voice: VoiceClient) -> Result<()> {
    ///     let source = FFmpegOpusAudio::from_probe("song.webm").await?;
    ///     voice.play(source).await
    /// }
    /// ```
    pub fn from_probe(source: impl Into<String>) -> FromProbe {
        FromProbe::new(source.into())
    }

    /// Finds the codec and bitrate (in kbps) of a path or URL. What cannot be found is `None`.
    pub fn probe(source: impl Into<String>) -> Probe {
        Probe::new(source.into())
    }
}

impl AudioSource for FFmpegOpusAudio {
    fn start(&mut self) -> Result<()> {
        if self.packets.is_none() {
            let output = format!(
                "-map_metadata -1 -f opus -c:a {} -b:a {}k -fec true -packet_loss 15",
                self.codec, self.bitrate
            );
            self.packets = Some(OggStream::new(self.settings.spawn(&output)?));
        }
        Ok(())
    }

    fn read(&mut self) -> Result<Vec<u8>> {
        self.start()?;
        let Some(packets) = &mut self.packets else { return Ok(Vec::new()) };
        while let Some(packet) = packets.next_packet()? {
            // The headers of the file are not audio.
            if !packet.is_empty() && !packet.starts_with(b"OpusHead") && !packet.starts_with(b"OpusTags") {
                return Ok(packet);
            }
        }
        packets.stream.check()?;
        Ok(Vec::new())
    }

    fn is_opus(&self) -> bool {
        true
    }

    fn cleanup(&mut self) {
        if let Some(packets) = &mut self.packets {
            packets.stream.cleanup();
        }
    }
}

type ProbeFn = dyn Fn(&str, &str) -> Result<ProbeResult> + Send + Sync;

/// The codec and the bitrate in kbps that a probe found.
type ProbeResult = (Option<String>, Option<u32>);

/// How [`FFmpegOpusAudio::probe`] looks at the audio.
#[derive(Clone, Default)]
pub enum ProbeMethod {
    /// With `ffprobe`. If that fails, [`Fallback`](Self::Fallback) is tried.
    #[default]
    Native,
    /// With `ffmpeg`, for when `ffprobe` is not installed.
    Fallback,
    /// With a function that gets the source and the executable. If that fails,
    /// [`Fallback`](Self::Fallback) is tried.
    Custom(Arc<ProbeFn>),
}

impl fmt::Debug for ProbeMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Native => "native",
            Self::Fallback => "fallback",
            Self::Custom(_) => "custom",
        })
    }
}

impl<F> From<F> for ProbeMethod
where
    F: Fn(&str, &str) -> Result<ProbeResult> + Send + Sync + 'static,
{
    fn from(function: F) -> Self {
        Self::Custom(Arc::new(function))
    }
}

builder! {
    /// The work done by [`FFmpegOpusAudio::from_probe`].
    pub struct FromProbe => FFmpegOpusAudio {
        [source: String],
        /// How to look at the audio.
        method: [into] ProbeMethod,
        /// The FFmpeg executable to use. The source uses it too.
        executable: [into] String,
    }
}

impl FromProbe {
    async fn run(self) -> Result<FFmpegOpusAudio> {
        let executable = self.executable.unwrap_or_else(|| "ffmpeg".into());
        let method = self.method.unwrap_or_default();
        let (codec, bitrate) = probe(&self.source, method, &executable).await;
        let source = FFmpegOpusAudio::new(self.source).executable(executable);
        Ok(source.codec(codec.as_deref().unwrap_or_default()).bitrate(bitrate.unwrap_or(128)))
    }
}

builder! {
    /// The work done by [`FFmpegOpusAudio::probe`].
    pub struct Probe => ProbeResult {
        [source: String],
        /// How to look at the audio.
        method: [into] ProbeMethod,
        /// The FFmpeg executable to use.
        executable: [into] String,
    }
}

impl Probe {
    async fn run(self) -> Result<ProbeResult> {
        let executable = self.executable.unwrap_or_else(|| "ffmpeg".into());
        Ok(probe(&self.source, self.method.unwrap_or_default(), &executable).await)
    }
}

async fn probe(source: &str, method: ProbeMethod, executable: &str) -> ProbeResult {
    let result = match &method {
        ProbeMethod::Native => probe_native(source, executable).await,
        ProbeMethod::Fallback => probe_fallback(source, executable).await,
        ProbeMethod::Custom(function) => {
            let (function, source, executable) = (function.clone(), source.to_owned(), executable.to_owned());
            let task = tokio::task::spawn_blocking(move || function(&source, &executable));
            task.await.unwrap_or_else(|error| Err(error.into()))
        }
    };
    let error = match result {
        Ok(found) => return found,
        Err(error) => error,
    };
    if matches!(method, ProbeMethod::Fallback) {
        log::error!("Probe '{method:?}' using '{executable}' failed: {error}");
        return (None, None);
    }
    log::error!("Probe '{method:?}' using '{executable}' failed, trying fallback: {error}");
    probe_fallback(source, executable).await.unwrap_or_else(|error| {
        log::error!("Fallback probe using '{executable}' failed: {error}");
        (None, None)
    })
}

async fn output(executable: &str, args: &[&str]) -> Result<std::process::Output> {
    let mut command = command(executable);
    command.args(args);
    let mut command = tokio::process::Command::from(command);
    let output = command.kill_on_drop(true).output();
    let output = tokio::time::timeout(Duration::from_secs(20), output).await?;
    output.map_err(|error| spawn_error(executable, &error))
}

async fn probe_native(source: &str, executable: &str) -> Result<ProbeResult> {
    let ffprobe = match executable {
        "ffmpeg" => "ffprobe",
        "avconv" => "avprobe",
        other => other,
    };
    let args = ["-v", "quiet", "-print_format", "json", "-show_streams", "-select_streams", "a:0", source];
    let output = output(ffprobe, &args).await?;
    if !output.status.success() {
        return Err(Error::msg(format!("{ffprobe} returned {}", output.status)));
    }
    let data: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let stream = data["streams"].get(0).ok_or_else(|| Error::msg("there is no audio"))?;
    let bitrate = stream["bit_rate"].as_str().and_then(|rate| rate.parse::<f64>().ok()).unwrap_or(0.0);
    let codec = stream["codec_name"].as_str().map(str::to_owned);
    Ok((codec, Some(((bitrate / 1000.0).round() as u32).max(512))))
}

async fn probe_fallback(source: &str, executable: &str) -> Result<ProbeResult> {
    // FFmpeg describes the input on stderr and then fails, because it was not told where to write.
    let output = output(executable, &["-hide_banner", "-i", source]).await?;
    Ok(parse_probe(&String::from_utf8_lossy(&output.stderr)))
}

fn parse_probe(text: &str) -> ProbeResult {
    let stream = text.lines().filter_map(|line| line.split_once("Stream #0")).find_map(|(_, line)| {
        let (_, codec) = line.split_once("Audio: ")?;
        codec.split(|c: char| !c.is_alphanumeric() && c != '_').next()
    });
    let rate = text.match_indices("b/s").find_map(|(at, _)| {
        let number = text[..at].strip_suffix(['k', 'K'])?.strip_suffix(' ')?;
        number.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()
    });
    (stream.map(str::to_owned), rate.map(|rate| rate.max(512)))
}

/// Adds a volume control to another source, which must not be Opus.
pub struct PCMVolumeTransformer {
    /// The source whose volume is changed.
    pub original: Box<dyn AudioSource>,
    volume: f64,
}

impl fmt::Debug for PCMVolumeTransformer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PCMVolumeTransformer").field("volume", &self.volume).finish_non_exhaustive()
    }
}

impl PCMVolumeTransformer {
    /// Wraps a source. A volume of 1.0 changes nothing. Fails if the source is Opus.
    pub fn new(original: impl AudioSource, volume: f64) -> Result<Self> {
        if original.is_opus() {
            return Err(Error::client("AudioSource must not be Opus encoded."));
        }
        Ok(PCMVolumeTransformer { original: Box::new(original), volume: volume.max(0.0) })
    }

    /// The volume, where 1.0 is 100%.
    pub fn volume(&self) -> f64 {
        self.volume
    }

    /// Changes the volume. More than 2.0 sounds like 2.0. To do this while the audio plays, see [`Source`].
    pub fn set_volume(&mut self, volume: f64) {
        self.volume = volume.max(0.0);
    }
}

impl AudioSource for PCMVolumeTransformer {
    fn start(&mut self) -> Result<()> {
        self.original.start()
    }

    fn read(&mut self) -> Result<Vec<u8>> {
        let mut frame = self.original.read()?;
        let volume = self.volume.min(2.0);
        for sample in frame.as_chunks_mut::<2>().0 {
            let louder = f64::from(i16::from_le_bytes(*sample)) * volume;
            // `as` stops at the limits of an i16.
            *sample = (louder.floor() as i16).to_le_bytes();
        }
        Ok(frame)
    }

    fn cleanup(&mut self) {
        self.original.cleanup();
    }
}

/// Called when the audio has ended or was stopped, with the error if there was one.
pub(crate) type After = Box<dyn FnOnce(Option<Error>) -> Result<()> + Send>;

struct Control {
    source: Source,
    ended: bool,
    paused: bool,
    /// When the frame with number `frames` is due is counted from here.
    start: Instant,
    frames: u32,
}

/// Controls the thread that plays a source.
pub(crate) struct AudioPlayer {
    control: StdMutex<Control>,
    changed: Condvar,
}

impl AudioPlayer {
    pub(crate) fn start(
        mut source: Source,
        voice: &VoiceClient,
        encoder: Option<Encoder>,
        after: Option<After>,
    ) -> Result<Arc<Self>> {
        source.start()?;
        let control = Control { source, ended: false, paused: false, start: Instant::now(), frames: 0 };
        let player = Arc::new(AudioPlayer { control: StdMutex::new(control), changed: Condvar::new() });
        let (shared, voice) = (player.clone(), voice.clone());
        let runtime = tokio::runtime::Handle::current();
        let run = move || {
            // So that `after` can spawn tasks.
            let _runtime = runtime.enter();
            shared.run(&voice, encoder, after, &runtime);
        };
        thread::Builder::new().name("audio-player".into()).spawn(run)?;
        Ok(player)
    }

    fn control(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(
        &self,
        voice: &VoiceClient,
        encoder: Option<Encoder>,
        after: Option<After>,
        runtime: &tokio::runtime::Handle,
    ) {
        let played = catch_unwind(AssertUnwindSafe(|| self.play(voice, encoder, runtime)));
        let error = match played {
            Ok(result) => result.err(),
            Err(panic) => Some(panic_error("the audio source", &*panic)),
        };
        self.stop();
        voice.speak(SpeakingState::None);
        let mut source = self.source();
        match after {
            Some(after) => match catch_unwind(AssertUnwindSafe(|| after(error))) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => log::error!("Calling the after function failed. {error:?}"),
                Err(_) => log::error!("Calling the after function failed. It panicked."),
            },
            None => {
                if let Some(error) = error {
                    log::error!("Exception in voice thread: {error:?}");
                }
            }
        }
        if catch_unwind(AssertUnwindSafe(|| source.cleanup())).is_err() {
            log::error!("Cleaning up an audio source failed. It panicked.");
        }
    }

    fn play(
        &self,
        voice: &VoiceClient,
        mut encoder: Option<Encoder>,
        runtime: &tokio::runtime::Handle,
    ) -> Result<()> {
        self.restart_clock();
        voice.speak(SpeakingState::Voice);
        loop {
            let mut source = {
                let mut control = self.control();
                if control.paused && !control.ended {
                    send_silence(voice);
                    let waiting = |control: &mut Control| control.paused && !control.ended;
                    let waited = self.changed.wait_while(control, waiting);
                    control = waited.unwrap_or_else(PoisonError::into_inner);
                }
                if control.ended {
                    break;
                }
                control.source.clone()
            };
            let mut data = source.read()?;
            if data.is_empty() {
                break;
            }
            if !voice.is_connected() {
                let timeout = voice.timeout();
                log::debug!("Not connected, waiting for {timeout:?}...");
                let ended = || self.control().ended;
                if !runtime.block_on(voice.wait_connected(timeout, ended)) {
                    log::debug!("Aborting playback");
                    return Ok(());
                }
                log::debug!("Reconnected, resuming playback");
                voice.speak(SpeakingState::Voice);
                self.restart_clock();
            }
            if let Some(encoder) = encoder.as_mut().filter(|_| !source.is_opus()) {
                data = encoder.encode(&data, Encoder::SAMPLES_PER_FRAME)?;
            }
            voice.send_opus(&data)?;
            let due = {
                let mut control = self.control();
                control.frames += 1;
                // One frame ahead, like discord.py.
                control.start + DELAY * (control.frames + 1)
            };
            thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        if voice.is_connected() {
            send_silence(voice);
        }
        Ok(())
    }

    fn restart_clock(&self) {
        let mut control = self.control();
        control.start = Instant::now();
        control.frames = 0;
    }

    pub(crate) fn stop(&self) {
        self.control().ended = true;
        self.changed.notify_all();
    }

    pub(crate) fn pause(&self) {
        self.control().paused = true;
    }

    pub(crate) fn resume(&self) {
        self.restart_clock();
        self.control().paused = false;
        self.changed.notify_all();
    }

    pub(crate) fn is_playing(&self) -> bool {
        let control = self.control();
        !control.paused && !control.ended
    }

    pub(crate) fn is_paused(&self) -> bool {
        let control = self.control();
        control.paused && !control.ended
    }

    pub(crate) fn source(&self) -> Source {
        self.control().source.clone()
    }

    /// Like discord.py, this also resumes a paused player.
    pub(crate) fn set_source(&self, source: Source) {
        self.control().source = source;
        self.resume();
    }
}

fn send_silence(voice: &VoiceClient) {
    for _ in 0..5 {
        // An error here has no consequences.
        let _ = voice.send_opus(&OPUS_SILENCE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_split_like_a_shell() {
        let words = split_options(r#"-vn  -af "volume=0.5, \"x\"" 'a b' c\ d "" "#).unwrap();
        assert_eq!(words, ["-vn", "-af", r#"volume=0.5, "x""#, "a b", "c d", ""]);
        assert_eq!(split_options("'open").unwrap_err().to_string(), "No closing quotation");
    }

    #[test]
    fn probing_reads_ffmpegs_output() {
        let text = "  Duration: 00:03:00.00, start: 0.0, bitrate: 640 kb/s\n\
                    \x20   Stream #0:0(eng): Audio: opus (Opus), 48000 Hz, stereo, fltp\n";
        assert_eq!(parse_probe(text), (Some("opus".into()), Some(640)));
        assert_eq!(parse_probe("Stream #0:0: Audio: mp3, 128 kb/s").1, Some(512));
        assert_eq!(parse_probe("nothing"), (None, None));
    }

    #[test]
    fn pcm_is_read_in_full_frames_and_scaled() {
        let sample = [0x00, 0x40, 0x00, 0xc0]; // 16384 and -16384
        let stream = std::io::Cursor::new(sample.repeat(960 + 10));
        let mut source = PCMVolumeTransformer::new(PCMAudio::new(stream), 0.5).unwrap();
        let frame = source.read().unwrap();
        assert_eq!(frame.len(), Encoder::FRAME_SIZE);
        assert_eq!(frame[..4], [0x00, 0x20, 0x00, 0xe0]);
        // The rest is too short for a frame, which ends the audio.
        assert!(source.read().unwrap().is_empty());

        source.set_volume(-1.0);
        assert_eq!(source.volume(), 0.0);
        source.original = Box::new(PCMAudio::new(std::io::Cursor::new(sample.repeat(960))));
        source.set_volume(4.0);
        assert_eq!(source.read().unwrap()[..4], [0xff, 0x7f, 0x00, 0x80]);

        let opus = PCMVolumeTransformer::new(FFmpegOpusAudio::new("a.opus"), 1.0);
        assert_eq!(opus.unwrap_err().to_string(), "AudioSource must not be Opus encoded.");
    }

    #[test]
    fn a_missing_ffmpeg_is_reported_when_playing_starts() {
        let mut source = FFmpegPCMAudio::new("song.mp3").executable("no-such-ffmpeg");
        let error = source.start().unwrap_err();
        assert_eq!(error.to_string(), "no-such-ffmpeg was not found.");
        assert!(error.is_client_exception());
    }

    #[test]
    fn a_source_can_be_changed_while_it_plays() {
        let source = PCMVolumeTransformer::new(PCMAudio::new(std::io::empty()), 1.0).unwrap();
        let handle = Source::new(source);
        assert_eq!(handle.with(|it: &mut PCMVolumeTransformer| it.set_volume(0.25)), Some(()));
        assert_eq!(handle.with(|it: &mut PCMVolumeTransformer| it.volume()), Some(0.25));
        assert_eq!(handle.with(|_: &mut PCMAudio| ()), None);
    }
}
