use discord::prelude::*;

#[bot::hybrid_group(invoke_without_command = true)]
async fn group(ctx: Context) {
    let _ = ctx;
}

#[derive(app_commands::Enum)]
enum Single {
    One,
}

#[derive(app_commands::Union)]
enum NotTypes {
    Member,
}

fn main() {}
