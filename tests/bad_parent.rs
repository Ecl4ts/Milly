//! A `parent` that is not a command. It stops every bot of the program, so it has a file of its own.

use discord::prelude::*;

async fn ordinary() {}

#[bot::command(parent = ordinary)]
async fn lost(_ctx: Context) {}

#[tokio::test]
async fn a_parent_must_be_a_command() {
    let error = Bot::new("!", Intents::default()).start("token").await.unwrap_err();
    assert!(error.to_string().contains("`parent` of a command"), "{error}");
}
