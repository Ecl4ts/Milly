use discord::prelude::*;

#[bot::command(nme = "x")]
async fn ping(ctx: Context) {
    let _ = ctx;
}

#[bot::command(aliases = "p")]
async fn pong(ctx: Context) {
    let _ = ctx;
}

fn main() {}
