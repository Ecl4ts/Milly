use discord::prelude::*;

#[bot::command]
async fn say(ctx: Context, #[rest] text: String, times: i64) {
    let _ = (ctx, text, times);
}

fn main() {}
