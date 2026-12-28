//! Tic-tac-toe with buttons: say `$tic`.

use discord::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum Player {
    X,
    O,
}

struct TicTacToe {
    current_player: Player,
    board: [[Option<Player>; 3]; 3],
}

#[ui::view]
impl TicTacToe {}

impl TicTacToe {
    fn winner(&self) -> Option<Player> {
        let board = &self.board;
        let rows = (0..3).map(|y| [board[y][0], board[y][1], board[y][2]]);
        let columns = (0..3).map(|x| [board[0][x], board[1][x], board[2][x]]);
        let diagonals = [[board[0][0], board[1][1], board[2][2]], [board[0][2], board[1][1], board[2][0]]];
        rows.chain(columns).chain(diagonals).find_map(|line| match line {
            [Some(a), Some(b), Some(c)] if a == b && b == c => Some(a),
            _ => None,
        })
    }
}

fn square(x: usize, y: usize) -> Button {
    Button::new().style(ButtonStyle::Secondary).label("\u{200b}").row(y as u8).callback_with_self(
        move |button, interaction| async move {
            let Some(view) = button.view().and_then(|view| View::<TicTacToe>::downcast(&view)) else {
                return Ok(());
            };
            let mut game = view.state_mut().await;
            if game.board[y][x].is_some() {
                return Ok(());
            }
            let player = game.current_player;
            let (label, style, next) = match player {
                Player::X => ("X", ButtonStyle::Danger, Player::O),
                Player::O => ("O", ButtonStyle::Success, Player::X),
            };
            button.set_style(style);
            button.set_label(label);
            button.set_disabled(true);
            game.board[y][x] = Some(player);
            game.current_player = next;

            let winner = game.winner();
            let content = match winner {
                Some(Player::X) => "X won!",
                Some(Player::O) => "O won!",
                None if game.board.iter().flatten().all(Option::is_some) => "It's a tie!",
                None if next == Player::X => "It is now X's turn",
                None => "It is now O's turn",
            };
            if winner.is_some() || content == "It's a tie!" {
                for child in view.children().iter().filter_map(|item| Button::from_item(item).ok()) {
                    child.set_disabled(true);
                }
                view.stop();
            }
            interaction.response.edit_message().content(content).view(&view).await?;
            Ok(())
        },
    )
}

/// Starts a tic-tac-toe game with yourself.
#[bot::command]
async fn tic(ctx: Context) {
    let view = View::new(TicTacToe { current_player: Player::X, board: [[None; 3]; 3] });
    for x in 0..3 {
        for y in 0..3 {
            view.add_item(square(x, y))?;
        }
    }
    ctx.send("Tic Tac Toe: X goes first").view(view).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    commands::Bot::new(commands::when_mentioned_or(["$"]), intents).run(std::env::var("DISCORD_TOKEN")?).await
}
