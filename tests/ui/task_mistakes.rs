use discord::prelude::*;

#[tasks::loop_(second = 5.0)]
async fn unknown_option() {}

#[tasks::loop_(seconds = -5)]
async fn negative() {}

#[tasks::loop_(5.0)]
async fn positional() {}

#[tasks::loop_(seconds = 5, time = tasks::Time::new(1, 0, 0))]
async fn both() {}

#[tasks::loop_(count = 0)]
async fn never() {}

#[tasks::loop_(seconds = 5)]
async fn borrows(name: &str) {}

#[tasks::before_loop]
async fn before_what() {}

struct Printer;

#[commands::cog]
impl Printer {
    #[tasks::loop_(seconds = 5)]
    async fn printer(&self) {}

    #[tasks::before_loop(print)]
    async fn before_printer(&self) {}
}

fn main() {}
