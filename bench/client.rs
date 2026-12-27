//! The Rust side of the memory benchmark. See `bench/README.md`.

use std::time::Duration;

use discord::{Client, Intents};

#[tokio::main(flavor = "current_thread")]
async fn main() -> discord::Result<()> {
    let mut args = std::env::args().skip(1);
    let (api, gateway) = (args.next().expect("api"), args.next().expect("gateway"));
    let mut intents = Intents::default();
    intents.members = true;
    intents.message_content = true;
    let client =
        Client::new(intents).api_base(api).gateway_url(gateway).guild_ready_timeout(Duration::from_secs(3));
    let runner = client.clone();
    tokio::spawn(async move { runner.start("token").await });
    client.wait_until_ready().await;
    let guilds = client.guilds();
    let members: usize = guilds.iter().map(|guild| guild.members().len()).sum();
    println!("ready guilds={} members={members}", guilds.len());
    drop(guilds);
    // The benchmark script ends the process.
    std::future::pending::<()>().await;
    Ok(())
}
