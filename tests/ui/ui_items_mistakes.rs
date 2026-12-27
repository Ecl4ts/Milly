use discord::prelude::*;
use discord::ui::TextInput;

#[derive(ui::Items)]
struct Feedback {
    #[item(label = "Name")]
    name: TextInput,
}

fn main() {}
