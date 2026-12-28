//! A music bot. It needs FFmpeg and the `voice` feature:
//! `cargo run --example basic_voice --features voice`, then `!play song.mp3` in a voice channel.
//!
//! discord.py's example also downloads from video sites with a Python package. Here `!stream` plays
//! any address that FFmpeg can open.

use discord::prelude::*;
use discord::{FFmpegPCMAudio, PCMVolumeTransformer, VocalGuildChannel};

struct Music;

impl Music {
    async fn start(&self, ctx: &Context, audio: FFmpegPCMAudio) -> discord::Result<()> {
        // `ensure_voice` has connected, but the bot may have been kicked out since.
        let Some(voice) = ctx.voice_client() else { return Ok(()) };
        let report = |error: Option<discord::Error>| {
            if let Some(error) = error {
                eprintln!("Player error: {error}");
            }
        };
        voice.play(PCMVolumeTransformer::new(audio, 0.5)?).after(report).await
    }
}

#[commands::cog]
impl Music {
    /// Joins a voice channel
    #[commands::command]
    #[commands::guild_only]
    async fn join(&self, ctx: Context, #[rest] channel: VoiceChannel) {
        match ctx.voice_client() {
            Some(voice) => voice.move_to(&channel).await?,
            None => {
                channel.connect().await?;
            }
        }
    }

    /// Plays a file from the local filesystem
    #[commands::command]
    #[commands::is_owner]
    async fn play(&self, ctx: Context, #[rest] query: String) {
        self.start(&ctx, FFmpegPCMAudio::new(query.as_str())).await?;
        ctx.send(format!("Now playing: {query}")).await?;
    }

    /// Streams from a url
    #[commands::command]
    async fn stream(&self, ctx: Context, #[rest] url: String) {
        // FFmpeg would also open local files, which are not for everyone.
        if !url.starts_with("https://") && !url.starts_with("http://") {
            ctx.send("That is not an address.").await?;
            return;
        }
        // These options keep the stream going after short interruptions.
        let reconnect = "-reconnect 1 -reconnect_streamed 1 -reconnect_delay_max 5";
        self.start(&ctx, FFmpegPCMAudio::new(url.as_str()).before_options(reconnect).options("-vn")).await?;
        ctx.send(format!("Now playing: {url}")).await?;
    }

    /// Changes the player's volume
    #[commands::command]
    async fn volume(&self, ctx: Context, volume: u32) {
        let Some(source) = ctx.voice_client().and_then(|voice| voice.source()) else {
            ctx.send("Not playing anything.").await?;
            return;
        };
        source.with(|source: &mut PCMVolumeTransformer| source.set_volume(f64::from(volume) / 100.0));
        ctx.send(format!("Changed volume to {volume}%")).await?;
    }

    /// Stops and disconnects the bot from voice
    #[commands::command]
    async fn stop(&self, ctx: Context) {
        if let Some(voice) = ctx.voice_client() {
            voice.disconnect().await?;
        }
    }

    #[commands::before_invoke(play)]
    async fn before_play(&self, ctx: Context) {
        ensure_voice(&ctx).await?;
    }

    #[commands::before_invoke(stream)]
    async fn before_stream(&self, ctx: Context) {
        ensure_voice(&ctx).await?;
    }
}

/// Joins the author's channel, or stops what is playing.
async fn ensure_voice(ctx: &Context) -> discord::Result<()> {
    if let Some(voice) = ctx.voice_client() {
        voice.stop();
        return Ok(());
    }
    let channel = ctx.author.as_member().and_then(|member| member.voice()?.channel);
    match channel {
        Some(VocalGuildChannel::Voice(channel)) => channel.connect().await?,
        Some(VocalGuildChannel::Stage(channel)) => channel.connect().await?,
        None => {
            ctx.send("You are not connected to a voice channel.").await?;
            return Err(discord::Error::msg("Author not connected to a voice channel."));
        }
    };
    Ok(())
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    let bot = commands::Bot::new(commands::when_mentioned_or(["!"]), intents)
        .description("Relatively simple music bot example");
    bot.add_cog(Music).await?;
    bot.run(std::env::var("DISCORD_TOKEN")?).await
}
