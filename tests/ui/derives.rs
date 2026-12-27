use discord::prelude::*;

#[derive(commands::Union)]
enum Target {
    Member(Member),
    Nobody,
}

#[derive(commands::Literal)]
enum Size {
    #[literal(1.5)]
    Small,
}

#[derive(commands::FlagConverter)]
struct Spaces {
    #[flag(name = "two words")]
    words: String,
}

#[derive(commands::FlagConverter)]
struct Twice {
    a: String,
    #[flag(aliases = ["a"])]
    b: String,
}

#[derive(commands::FlagConverter)]
struct Unknown {
    #[flag(nme = "x")]
    a: String,
}

struct NotAConverter;

#[derive(commands::FlagConverter)]
struct Unsupported {
    a: NotAConverter,
}

fn main() {}
