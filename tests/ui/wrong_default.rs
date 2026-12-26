use discord::prelude::*;

#[bot::command]
async fn ping(ctx: Context, #[default("one")] times: i64) {
    let _ = (ctx, times);
}

fn main() {}
