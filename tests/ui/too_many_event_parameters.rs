use discord::prelude::*;

#[bot::event]
async fn on_message(message: Message, extra: String) {
    let _ = (message, extra);
}

#[bot::event]
async fn on_ready(message: Message) {
    let _ = message;
}

fn main() {}
