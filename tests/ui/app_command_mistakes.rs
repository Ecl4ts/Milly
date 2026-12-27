use discord::app_commands::Choice;
use discord::prelude::*;

struct Pizza;

#[bot::tree::command]
async fn no_such_type(interaction: Interaction, pizza: Pizza) {
    let _ = (interaction, pizza);
}

#[bot::tree::command]
#[app_commands::describe(pizzas = "How many")]
async fn no_such_parameter(interaction: Interaction, amount: i64) {
    let _ = (interaction, amount);
}

#[bot::tree::command(colour = "red")]
async fn no_such_argument(interaction: Interaction) {
    let _ = interaction;
}

async fn takes_nothing() -> Vec<Choice<String>> {
    vec![]
}

#[bot::tree::command]
#[app_commands::autocomplete(name = takes_nothing)]
async fn wrong_autocomplete(interaction: Interaction, name: String) {
    let _ = (interaction, name);
}

#[bot::tree::command]
async fn context_instead(ctx: Context) {
    let _ = ctx;
}

fn main() {}
