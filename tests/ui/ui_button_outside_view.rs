use discord::prelude::*;

struct Menu;

impl Menu {
    #[ui::button(label = "x")]
    async fn press(&self, interaction: Interaction) {
        let _ = interaction;
    }
}

fn main() {}
