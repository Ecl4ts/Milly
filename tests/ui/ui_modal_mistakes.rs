use discord::prelude::*;
use discord::ui::TextInput;

#[derive(ui::Items)]
struct Feedback {
    #[item]
    name: TextInput,
}

#[ui::modal(titel = "Feedback")]
impl Feedback {
    async fn on_submit(&self, _interaction: Interaction) {}
}

#[derive(ui::Items)]
enum NotAStruct {
    A,
}

fn main() {}
