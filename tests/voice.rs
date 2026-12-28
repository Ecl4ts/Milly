//! Voice connections against a fake voice server.

mod common;

use std::num::NonZeroU16;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use common::World;
use davey::{DaveSession, MediaType};
use discord::opus::{Application, Encoder};
use discord::prelude::*;
use discord::{
    AudioSource, Error, FFmpegPCMAudio, PCMAudio, PCMVolumeTransformer, Result, VocalGuildChannel,
    VoiceProtocol, VoiceServerUpdate, VoiceState,
};
use discord_mock::voice::{SECRET_KEY, SSRC, VoiceConnection, VoiceServer};
use discord_mock::{Gateway, data};
use openmls::prelude::tls_codec::{DeserializeBytes, Serialize, VLBytes};
use openmls::prelude::{
    BasicCredential, ExternalProposal, ExternalSender, GroupId, KeyPackageIn, MlsMessageIn, OpenMlsProvider,
    ProtocolVersion, SenderExtensionIndex, SignatureScheme,
};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use serde_json::{Value, json};

const XCHACHA: &str = "aead_xchacha20_poly1305_rtpsize";
const AES: &str = "aead_aes256_gcm_rtpsize";
const LOUNGE_ID: u64 = 4002;

async fn world() -> World {
    let mut guild = data::guild();
    guild["channels"].as_array_mut().unwrap().push(data::channel(LOUNGE_ID, "lounge", 2));
    common::world(vec![guild]).await
}

fn voice_channel(world: &World, id: u64) -> VoiceChannel {
    match world.bot.get_channel(id) {
        Some(Channel::Voice(channel)) => channel,
        other => panic!("no voice channel: {other:?}"),
    }
}

async fn voice_state(gateway: &mut Gateway, channel_id: Option<u64>, session_id: &str) {
    let state = json!({
        "guild_id": data::GUILD_ID.to_string(),
        "channel_id": channel_id.map(|id| id.to_string()),
        "user_id": data::BOT_ID.to_string(),
        "session_id": session_id,
        "deaf": false, "mute": false, "self_deaf": true, "self_mute": false,
        "self_video": false, "suppress": false,
    });
    gateway.event("VOICE_STATE_UPDATE", state).await;
}

async fn voice_server(gateway: &mut Gateway, server: &VoiceServer, token: &str) {
    let update = json!({
        "guild_id": data::GUILD_ID.to_string(), "token": token, "endpoint": server.endpoint(),
    });
    gateway.event("VOICE_SERVER_UPDATE", update).await;
}

/// Answers the request to join a channel like Discord does, and returns the request.
async fn let_in(gateway: &mut Gateway, server: &VoiceServer, channel_id: u64) -> Value {
    let request = gateway.expect_op(4).await["d"].take();
    assert_eq!(request["channel_id"], channel_id.to_string());
    voice_state(gateway, Some(channel_id), "voice-session").await;
    voice_server(gateway, server, "voice-token").await;
    request
}

/// Connects the bot to the voice channel.
async fn join(world: &mut World, server: &VoiceServer, mode: &str) -> (VoiceClient, VoiceConnection) {
    let connecting = tokio::spawn(voice_channel(world, data::VOICE_ID).connect().into_future());
    let_in(&mut world.gateway, server, data::VOICE_ID).await;
    let connection = server.session(mode, 0).await;
    (connecting.await.unwrap().unwrap(), connection)
}

/// Decrypts an audio packet. Returns the sequence number, the timestamp and the audio.
fn open(packet: &[u8], mode: &str) -> (u16, u32, Vec<u8>) {
    let (header, rest) = packet.split_at(12);
    let (sealed, counter) = rest.split_at(rest.len() - 4);
    assert_eq!(header[..2], [0x80, 0x78]);
    assert_eq!(header[8..], SSRC.to_be_bytes());
    let mut nonce = [0; 24];
    nonce[..4].copy_from_slice(counter);
    let payload = Payload { msg: sealed, aad: header };
    let audio = if mode == AES {
        let nonce: [u8; 12] = nonce[..12].try_into().unwrap();
        aes_gcm::Aes256Gcm::new(&SECRET_KEY.into()).decrypt(&nonce.into(), payload)
    } else {
        chacha20poly1305::XChaCha20Poly1305::new(&SECRET_KEY.into()).decrypt(&nonce.into(), payload)
    };
    let sequence = u16::from_be_bytes([header[2], header[3]]);
    let timestamp = u32::from_be_bytes(header[4..8].try_into().unwrap());
    (sequence, timestamp, audio.expect("the packet can't be decrypted"))
}

/// A loud square wave with this many frames of 20 ms.
struct Tone(u32);

impl AudioSource for Tone {
    fn read(&mut self) -> Result<Vec<u8>> {
        if self.0 == 0 {
            return Ok(Vec::new());
        }
        self.0 -= 1;
        let sample = |i: usize| if (i / 48).is_multiple_of(2) { 12_000_i16 } else { -12_000 };
        Ok((0..Encoder::SAMPLES_PER_FRAME)
            .flat_map(|i| [sample(i), sample(i)])
            .flat_map(i16::to_le_bytes)
            .collect())
    }
}

/// Audio that is Opus already, and counts its cleanups.
struct Encoded(Vec<Vec<u8>>, Arc<AtomicU32>);

impl AudioSource for Encoded {
    fn read(&mut self) -> Result<Vec<u8>> {
        Ok(self.0.pop().unwrap_or_default())
    }
    fn is_opus(&self) -> bool {
        true
    }
    fn cleanup(&mut self) {
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

const SILENCE: [u8; 3] = [0xF8, 0xFF, 0xFE];

#[tokio::test]
async fn connect_play_and_disconnect() {
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let channel = voice_channel(&world, data::VOICE_ID);
    fn join(channel: &impl discord::abc::Connectable) -> discord::ConnectVoice {
        channel.connect().self_deaf(true).timeout(Duration::from_secs(10))
    }
    let connecting = tokio::spawn(join(&channel).into_future());
    let request = let_in(&mut world.gateway, &server, data::VOICE_ID).await;
    assert_eq!((&request["self_deaf"], &request["self_mute"]), (&json!(true), &json!(false)));
    let mut connection = server.session(XCHACHA, 0).await;
    let voice: VoiceClient = connecting.await.unwrap().unwrap();
    let guild: Guild = world.guild();
    assert!(guild.voice_client().is_some_and(|client| client.is_connected()));

    let expected = json!({
        "server_id": data::GUILD_ID.to_string(), "user_id": data::BOT_ID.to_string(),
        "session_id": "voice-session", "token": "voice-token", "max_dave_protocol_version": 1,
    });
    assert_eq!(connection.identify, expected);
    let expected =
        json!({ "protocol": "udp", "data": { "address": "203.0.113.9", "port": 50004, "mode": XCHACHA } });
    assert_eq!(connection.protocol, expected);

    assert!(voice.is_connected() && voice.wait_until_connected(Duration::ZERO).await);
    assert_eq!(
        (voice.channel().id, voice.guild().id, voice.user().id),
        (data::VOICE_ID, data::GUILD_ID, data::BOT_ID)
    );
    assert_eq!((voice.ssrc(), voice.mode().as_deref()), (SSRC, Some(XCHACHA)));
    assert_eq!((voice.secret_key(), voice.timeout()), (SECRET_KEY.to_vec(), Duration::from_secs(10)));
    assert_eq!(voice.session_id().as_deref(), Some("voice-session"));
    assert_eq!(voice.token().as_deref(), Some("voice-token"));
    assert_eq!(voice.endpoint(), Some(server.endpoint()));
    assert_eq!(voice.voice_privacy_code(), None);
    assert!(!format!("{voice:?}").contains("voice-token"));
    assert_eq!(world.guild().voice_client().unwrap().channel().id, data::VOICE_ID);
    assert_eq!(world.bot.voice_clients().len(), 1);
    let error = channel.connect().await.unwrap_err();
    assert_eq!(error.to_string(), "Already connected to a voice channel.");

    let (done, finished) = tokio::sync::oneshot::channel();
    voice
        .play(Tone(10))
        .application(Application::Audio)
        .after(|error| done.send(error).unwrap())
        .await
        .unwrap();
    assert!(voice.is_playing() && !voice.is_paused() && voice.source().is_some());
    let error = voice.play(Tone(1)).await.unwrap_err();
    assert_eq!(error.to_string(), "Already playing audio.");
    let error = voice.play(FFmpegPCMAudio::new("a.mp3")).await.unwrap_err();
    assert_eq!(error.to_string(), "Already playing audio.");
    assert_eq!(connection.expect_op(5).await, json!({ "speaking": 1, "delay": 0, "ssrc": SSRC }));

    let mut decoder = opus::Decoder::new(48_000, opus::Channels::Stereo).unwrap();
    let mut pcm = [0; 1920];
    let mut last = None;
    for _ in 0..10 {
        let (sequence, timestamp, audio) = open(&connection.packet().await, XCHACHA);
        if let Some((before, time)) = last.replace((sequence, timestamp)) {
            assert_eq!((sequence, timestamp), (before + 1, time + 960));
        }
        assert_eq!(decoder.decode(&audio, &mut pcm, false).unwrap(), 960);
    }
    let loudest = pcm.iter().map(|sample| sample.unsigned_abs()).max().unwrap();
    assert!(loudest > 6_000, "the tone arrived with a peak of only {loudest}");
    // Silence after the end keeps the last sound from being interpolated.
    for _ in 0..5 {
        assert_eq!(open(&connection.packet().await, XCHACHA).2, SILENCE);
    }
    assert!(finished.await.unwrap().is_none());
    assert_eq!(connection.expect_op(5).await["speaking"], 0);
    assert!(!voice.is_playing());

    // Nothing is sent after this, so `next` answers heartbeats until one has been timed.
    let heartbeats = tokio::time::timeout(Duration::from_millis(350), connection.next()).await;
    assert!(heartbeats.is_err(), "unexpected message");
    assert!(voice.latency() < 1.0 && voice.average_latency() < 1.0);

    let leaving = tokio::spawn(voice.disconnect().into_future());
    assert_eq!(world.gateway.expect_op(4).await["d"]["channel_id"], Value::Null);
    voice_state(&mut world.gateway, None, "voice-session").await;
    leaving.await.unwrap().unwrap();
    assert_eq!(connection.wait_closed().await, Some(1000));
    assert!(!voice.is_connected() && world.guild().voice_client().is_none());
    assert_eq!(voice.play(Tone(1)).await.unwrap_err().to_string(), "Not connected to voice.");
}

#[tokio::test]
async fn controls_while_playing() {
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let (voice, mut connection) = join(&mut world, &server, AES).await;

    let quiet = PCMVolumeTransformer::new(Tone(1000), 0.0).unwrap();
    voice.play(quiet).bitrate(64).await.unwrap();
    assert_eq!(connection.expect_op(5).await["speaking"], 1);
    open(&connection.packet().await, AES);
    voice.pause();
    assert!(voice.is_paused() && !voice.is_playing());
    assert_eq!(connection.expect_op(5).await["speaking"], 0);
    while open(&connection.packet().await, AES).2 != SILENCE {}
    for _ in 1..5 {
        assert_eq!(open(&connection.packet().await, AES).2, SILENCE);
    }
    let waited = tokio::time::timeout(Duration::from_millis(100), connection.packet()).await;
    assert!(waited.is_err(), "audio was sent while paused");
    voice.resume();
    assert!(voice.is_playing());
    assert_eq!(connection.expect_op(5).await["speaking"], 1);
    open(&connection.packet().await, AES);

    let cleanups = Arc::new(AtomicU32::new(0));
    voice.set_source(Encoded(vec![vec![1, 2, 3]; 1000], cleanups.clone())).unwrap();
    while open(&connection.packet().await, AES).2 != [1, 2, 3] {}
    voice.stop();
    assert!(!voice.is_playing() && voice.source().is_none());
    assert_eq!(connection.expect_op(5).await["speaking"], 0);
    let error = voice.set_source(Tone(1)).unwrap_err();
    assert_eq!(error.to_string(), "Not playing anything.");

    while open(&connection.packet().await, AES).2 != SILENCE {}
    for _ in 1..5 {
        connection.packet().await;
    }
    assert_eq!(cleanups.load(Ordering::SeqCst), 1);
    voice.send_audio_packet(b"opus", false).unwrap();
    assert_eq!(open(&connection.packet().await, AES).2, b"opus");
    let frame = Tone(1).read().unwrap();
    voice.send_audio_packet(&frame, true).unwrap();
    assert!(open(&connection.packet().await, AES).2.len() > 10);
}

#[tokio::test]
async fn errors_of_the_source_reach_after() {
    struct Broken;
    impl AudioSource for Broken {
        fn read(&mut self) -> Result<Vec<u8>> {
            Err(Error::msg("the disk is gone"))
        }
    }
    struct Panics;
    impl AudioSource for Panics {
        fn read(&mut self) -> Result<Vec<u8>> {
            panic!("oh no")
        }
    }
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let (voice, _connection) = join(&mut world, &server, XCHACHA).await;
    let error = voice.play(FFmpegPCMAudio::new("a.mp3").executable("no-such-ffmpeg")).await.unwrap_err();
    assert_eq!(error.to_string(), "no-such-ffmpeg was not found.");

    let (sender, mut errors) = tokio::sync::mpsc::unbounded_channel();
    let after = sender.clone();
    voice.play(Broken).after(move |error| after.send(error).unwrap()).await.unwrap();
    assert_eq!(errors.recv().await.unwrap().unwrap().to_string(), "the disk is gone");
    voice.stop();
    voice.play(Panics).after(move |error| sender.send(error).unwrap()).await.unwrap();
    assert!(errors.recv().await.unwrap().unwrap().to_string().contains("oh no"));
    voice.stop();
    voice.play(PCMAudio::new(std::io::empty())).await.unwrap();
}

#[tokio::test]
async fn moving_to_another_channel() {
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let (voice, mut connection) = join(&mut world, &server, XCHACHA).await;

    let lounge = voice_channel(&world, LOUNGE_ID);
    let moving = tokio::spawn(voice.move_to(&lounge).into_future());
    let other = VoiceServer::start().await;
    let_in(&mut world.gateway, &other, LOUNGE_ID).await;
    connection.close(4014).await;
    connection = other.session(XCHACHA, 0).await;
    moving.await.unwrap().unwrap();
    assert!(voice.is_connected());
    assert_eq!((voice.channel().id, voice.endpoint()), (LOUNGE_ID, Some(other.endpoint())));

    // Discord moves the bot to another server by itself.
    voice_server(&mut world.gateway, &server, "new-token").await;
    assert_eq!(connection.wait_closed().await, Some(4014));
    connection = server.session(XCHACHA, 0).await;
    assert_eq!(connection.identify["token"], "new-token");
    assert!(voice.wait_until_connected(Duration::from_secs(10)).await);

    // Someone disconnects the bot.
    voice_state(&mut world.gateway, None, "voice-session").await;
    world.gateway.expect_op(4).await;
    connection.wait_closed().await;
    assert!(!voice.is_connected() && world.guild().voice_client().is_none());
}

#[tokio::test]
async fn lost_connections_are_resumed_or_replaced() {
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let (voice, mut connection) = join(&mut world, &server, XCHACHA).await;
    connection.send_json(json!({ "op": 99, "d": { "new": true }, "seq": 5 })).await;
    connection.close(4015).await;

    let mut connection = server.accept().await;
    let resume = connection.expect_op(7).await;
    let expected = json!({ "server_id": data::GUILD_ID.to_string(), "session_id": "voice-session",
        "token": "voice-token", "seq_ack": 5 });
    assert_eq!(resume, expected);
    connection.send(8, json!({ "heartbeat_interval": 5000 })).await;
    connection.send(9, Value::Null).await;
    assert!(voice.wait_until_connected(Duration::from_secs(10)).await);
    voice.send_audio_packet(b"still here", false).unwrap();

    // The voice server crashed: leave, and join again.
    connection.close(4006).await;
    assert_eq!(world.gateway.expect_op(4).await["d"]["channel_id"], Value::Null);
    voice_state(&mut world.gateway, None, "voice-session").await;
    let_in(&mut world.gateway, &server, data::VOICE_ID).await;
    server.session(XCHACHA, 0).await;
    assert!(voice.wait_until_connected(Duration::from_secs(10)).await);
    assert!(world.guild().voice_client().is_some());
}

#[tokio::test]
async fn connecting_can_time_out() {
    let mut world = world().await;
    let connecting = voice_channel(&world, data::VOICE_ID).connect().timeout(Duration::from_millis(200));
    let error = connecting.await.unwrap_err();
    assert!(matches!(error, Error::TimeoutError), "{error:?}");
    assert_eq!(world.gateway.expect_op(4).await["d"]["channel_id"], data::VOICE_ID.to_string());
    assert_eq!(world.gateway.expect_op(4).await["d"]["channel_id"], Value::Null);
    assert!(world.guild().voice_client().is_none());
}

/// Plays Discord's part in setting up the encryption group with a second member, then checks that this
/// member can hear the bot.
#[tokio::test]
async fn audio_is_end_to_end_encrypted() {
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let connecting = tokio::spawn(voice_channel(&world, data::VOICE_ID).connect().into_future());
    let_in(&mut world.gateway, &server, data::VOICE_ID).await;
    let mut connection = server.session(XCHACHA, 1).await;
    let voice = connecting.await.unwrap().unwrap();
    assert!(!connection.expect_binary(26).await.is_empty());

    let crypto = OpenMlsRustCrypto::default();
    let signer = SignatureKeyPair::new(SignatureScheme::ECDSA_SECP256R1_SHA256).unwrap();
    let credential = BasicCredential::new(b"discord".to_vec()).into();
    let sender = ExternalSender::new(signer.to_public_vec().into(), credential);
    let sender = sender.tls_serialize_detached().unwrap();
    let mut listener =
        DaveSession::new(NonZeroU16::new(1).unwrap(), data::USER_ID, data::VOICE_ID, None).unwrap();
    listener.set_external_sender(&sender).unwrap();
    let package = listener.create_key_package().unwrap();
    connection.send_binary(1, 25, &sender).await;

    let package = KeyPackageIn::tls_deserialize_exact_bytes(&package).unwrap();
    let package = package.validate(crypto.crypto(), ProtocolVersion::Mls10).unwrap();
    let proposal = ExternalProposal::new_add::<OpenMlsRustCrypto>(
        package,
        GroupId::from_slice(&data::VOICE_ID.to_be_bytes()),
        0.into(),
        &signer,
        SenderExtensionIndex::new(0),
    );
    let proposal = VLBytes::new(proposal.unwrap().tls_serialize_detached().unwrap());
    let proposals = [&[0][..], &proposal.tls_serialize_detached().unwrap()].concat();
    connection.send_binary(2, 27, &proposals).await;

    let answer = connection.expect_binary(28).await;
    let (_, welcome) = MlsMessageIn::tls_deserialize_bytes(&answer).unwrap();
    let commit = &answer[..answer.len() - welcome.len()];
    listener.process_welcome(welcome, None).unwrap();
    listener.prepare_transition(0, 1).unwrap();
    connection.send_binary(3, 29, &[&[0, 7], commit].concat()).await;
    assert_eq!(connection.expect_op(23).await["transition_id"], 7);
    voice.send_audio_packet(b"too early", false).unwrap();
    assert_eq!(open(&connection.packet().await, XCHACHA).2, b"too early");
    connection.send(22, json!({ "transition_id": 7 })).await;
    // The answer to another message shows that the bot is done with the last one.
    connection.send(21, json!({ "transition_id": 8, "protocol_version": 1 })).await;
    assert_eq!(connection.expect_op(23).await["transition_id"], 8);

    let code = voice.voice_privacy_code().expect("no privacy code");
    assert_eq!(Some(&*code), listener.voice_privacy_code());
    voice.send_audio_packet(b"a secret of the bot", false).unwrap();
    let (_, _, sealed) = open(&connection.packet().await, XCHACHA);
    assert_ne!(sealed, b"a secret of the bot");
    let heard = listener.decrypt(data::BOT_ID, MediaType::AUDIO, &sealed).unwrap();
    assert_eq!(heard, b"a secret of the bot");

    // A broken commit is reported, and the bot offers a new key package.
    connection.send_binary(4, 29, &[0, 8, 1, 2, 3]).await;
    assert_eq!(connection.expect_op(31).await["transition_id"], 8);
    connection.expect_binary(26).await;

    // A member without DAVE joined, so the call is downgraded.
    connection.send(21, json!({ "transition_id": 9, "protocol_version": 0 })).await;
    assert_eq!(connection.expect_op(23).await["transition_id"], 9);
    connection.send(22, json!({ "transition_id": 9 })).await;
    connection.send(24, json!({ "epoch": 1, "protocol_version": 1 })).await;
    connection.expect_binary(26).await;
    voice.send_audio_packet(b"not a secret", false).unwrap();
    let (_, _, plain) = open(&connection.packet().await, XCHACHA);
    assert_eq!(plain, b"not a secret");
}

#[tokio::test]
async fn commands_can_use_the_voice_client() {
    #[bot::command]
    async fn leave(ctx: Context) {
        let channel = ctx.voice_client().map(|voice| voice.channel().name.clone());
        ctx.send(channel.unwrap_or_else(|| "nowhere".into())).await?;
    }
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let _voice = join(&mut world, &server, XCHACHA).await;
    world.gateway.event("MESSAGE_CREATE", data::message(1, "!leave")).await;
    let sent = world.mock.expect("POST", "/channels/{id}/messages").await.json();
    assert_eq!(sent["content"], voice_channel(&world, data::VOICE_ID).name);
}

/// A protocol like the ones for external audio servers: it only passes on what Discord sends.
#[derive(Clone)]
struct External {
    client: Client,
    channel: VocalGuildChannel,
    seen: tokio::sync::mpsc::UnboundedSender<String>,
    updates: Arc<tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<String>>>,
}

impl VoiceProtocol for External {
    fn new(client: Client, channel: VocalGuildChannel) -> Self {
        let (seen, updates) = tokio::sync::mpsc::unbounded_channel();
        Self { client, channel, seen, updates: Arc::new(updates.into()) }
    }
    fn client(&self) -> Client {
        self.client.clone()
    }
    fn channel(&self) -> VocalGuildChannel {
        self.channel.clone()
    }
    async fn on_voice_state_update(&self, state: VoiceState) -> Result<()> {
        let _ = self.seen.send(format!("state {}", state.channel.is_some()));
        Ok(())
    }
    async fn on_voice_server_update(&self, server: VoiceServerUpdate) -> Result<()> {
        let _ = self.seen.send(format!("server {}", server.token));
        Ok(())
    }
    async fn connect(&self, _: Duration, _: bool, self_deaf: bool, self_mute: bool) -> Result<()> {
        let change = self.channel.guild().change_voice_state(&self.channel);
        change.self_deaf(self_deaf).self_mute(self_mute).await?;
        let mut updates = self.updates.lock().await;
        assert_eq!(updates.recv().await.unwrap(), "state true");
        assert_eq!(updates.recv().await.unwrap(), "server voice-token");
        Ok(())
    }
    async fn disconnect(&self, _force: bool) -> Result<()> {
        self.channel.guild().change_voice_state(None::<VocalGuildChannel>).await?;
        self.cleanup();
        Ok(())
    }
}

#[tokio::test]
async fn a_voice_protocol_of_ones_own() {
    let mut world = world().await;
    let server = VoiceServer::start().await;
    let channel = voice_channel(&world, data::VOICE_ID);
    let connecting = tokio::spawn(channel.connect().cls::<External>().self_mute(true).into_future());
    assert_eq!(let_in(&mut world.gateway, &server, data::VOICE_ID).await["self_mute"], true);
    let external = connecting.await.unwrap().unwrap();
    assert_eq!(external.channel().id, data::VOICE_ID);
    assert!(external.client().get_guild(data::GUILD_ID).is_some());
    let guild = world.guild();
    assert!(guild.voice_protocol::<External>().is_some() && guild.voice_client().is_none());
    external.disconnect(false).await.unwrap();
    assert_eq!(world.gateway.expect_op(4).await["d"]["channel_id"], Value::Null);
    assert!(guild.voice_protocol::<External>().is_none());
}
