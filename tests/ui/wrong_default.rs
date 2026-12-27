use discord::prelude::*;

#[bot::command]
async fn ping(ctx: Context, #[default("red")] colour: discord::Colour) {
    let _ = (ctx, colour);
}

fn main() {}
