use discord::prelude::*;

struct Pizza;

#[bot::command]
async fn order(ctx: Context, pizza: Pizza) {
    let _ = (ctx, pizza);
}

fn main() {}
