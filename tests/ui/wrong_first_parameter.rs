use discord::prelude::*;

#[bot::command]
async fn double(number: i64) {
    let _ = number * 2;
}

#[bot::command]
async fn nothing() {}

fn main() {}
