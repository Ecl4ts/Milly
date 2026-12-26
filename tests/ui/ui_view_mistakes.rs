use discord::prelude::*;

struct Menu;

#[ui::view(timeot = 5)]
impl Menu {}

struct Other;

#[ui::view]
impl Other {
    #[ui::button(lable = "x")]
    async fn a(&self) {}

    #[ui::button]
    async fn b(interaction: Interaction) {
        let _ = interaction;
    }

    #[ui::button]
    fn c(&self) {}
}

fn main() {}
