use discord::prelude::*;

#[tasks::loop_(seconds = "5")]
async fn text() {}

#[tasks::loop_(seconds = 5)]
async fn heartbeat(bot: Bot) {}

#[tasks::before_loop(heartbeat)]
async fn before_heartbeat(count: u32) {}

fn main() {}
