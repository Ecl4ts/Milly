//! Splitting a message into arguments.

use super::errors::ArgumentParsingError;

const QUOTES: [(char, char); 17] = [
    ('"', '"'),
    ('‘', '’'),
    ('‚', '‛'),
    ('“', '”'),
    ('„', '‟'),
    ('⹂', '⹂'),
    ('「', '」'),
    ('『', '』'),
    ('〝', '〞'),
    ('﹁', '﹂'),
    ('﹃', '﹄'),
    ('＂', '＂'),
    ('｢', '｣'),
    ('«', '»'),
    ('‹', '›'),
    ('《', '》'),
    ('〈', '〉'),
];

fn is_quote(c: char) -> bool {
    QUOTES.iter().any(|(open, close)| *open == c || *close == c)
}

/// A position in a message that arguments are read from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StringView {
    /// The position in bytes.
    pub index: usize,
    /// Where the last operation started.
    pub previous: usize,
    /// The whole text.
    pub buffer: String,
}

impl StringView {
    /// Starts reading a text from the beginning.
    pub fn new(buffer: impl Into<String>) -> Self {
        Self { index: 0, previous: 0, buffer: buffer.into() }
    }

    fn rest(&self) -> &str {
        self.buffer.get(self.index..).unwrap_or_default()
    }

    /// The next character.
    pub fn current(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// Whether everything was read.
    pub fn eof(&self) -> bool {
        self.index >= self.buffer.len()
    }

    /// Goes back to before the last operation.
    pub fn undo(&mut self) {
        self.index = self.previous;
    }

    fn advance(&mut self, bytes: usize) -> &str {
        self.previous = self.index;
        self.index = (self.index + bytes).min(self.buffer.len());
        &self.buffer[self.previous..self.index]
    }

    /// Skips whitespace. Returns whether there was any.
    pub fn skip_ws(&mut self) -> bool {
        let rest = self.rest();
        let skipped = rest.len() - rest.trim_start().len();
        self.advance(skipped);
        skipped > 0
    }

    /// Skips a text if it comes next. Returns whether it did.
    pub fn skip_string(&mut self, text: &str) -> bool {
        let found = self.rest().starts_with(text);
        if found {
            self.advance(text.len());
        }
        found
    }

    /// Reads everything that is left.
    pub fn read_rest(&mut self) -> String {
        self.advance(usize::MAX - self.buffer.len()).to_owned()
    }

    /// Reads up to the next whitespace.
    pub fn get_word(&mut self) -> String {
        let end = self.rest().find(char::is_whitespace).unwrap_or(self.rest().len());
        self.advance(end).to_owned()
    }

    /// Reads one argument, which is a word or a quoted text. Quotes are escaped with a backslash.
    pub fn get_quoted_word(&mut self) -> Result<Option<String>, ArgumentParsingError> {
        let Some(first) = self.current() else { return Ok(None) };
        let close = QUOTES.iter().find(|(open, _)| *open == first).map(|(_, close)| *close);
        let mut result = String::new();
        if close.is_none() {
            result.push(first);
        }
        self.previous = self.index;
        self.index += first.len_utf8();
        loop {
            let Some(current) = self.current() else {
                return match close {
                    Some(close_quote) => Err(ArgumentParsingError::ExpectedClosingQuoteError { close_quote }),
                    None => Ok(Some(result)),
                };
            };
            let after = self.index + current.len_utf8();
            if current == '\\' {
                let next = self.buffer[after..].chars().next();
                self.index = after;
                match (next, close) {
                    (None, Some(close_quote)) => {
                        return Err(ArgumentParsingError::ExpectedClosingQuoteError { close_quote });
                    }
                    // A trailing backslash is dropped, as in discord.py.
                    (None, None) => return Ok(Some(result)),
                    (Some(next), _) => {
                        let escapes =
                            close.map_or_else(|| is_quote(next), |close| next == first || next == close);
                        if escapes {
                            result.push(next);
                            self.index += next.len_utf8();
                        } else {
                            result.push(current);
                        }
                    }
                }
                continue;
            }
            match close {
                None if is_quote(current) => {
                    return Err(ArgumentParsingError::UnexpectedQuoteError { quote: current });
                }
                None if current.is_whitespace() => return Ok(Some(result)),
                Some(close) if current == close => {
                    self.index = after;
                    return match self.current() {
                        Some(char) if !char.is_whitespace() => {
                            Err(ArgumentParsingError::InvalidEndOfQuotedStringError { char })
                        }
                        _ => Ok(Some(result)),
                    };
                }
                _ => {
                    result.push(current);
                    self.index = after;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Result<Vec<String>, ArgumentParsingError> {
        let mut view = StringView::new(text);
        let mut out = Vec::new();
        loop {
            view.skip_ws();
            match view.get_quoted_word()? {
                Some(word) => out.push(word),
                None => return Ok(out),
            }
        }
    }

    #[test]
    fn splits_words_and_quotes() {
        assert_eq!(words("a  b\nc").unwrap(), ["a", "b", "c"]);
        assert_eq!(words("\"a b\" 「c d」 «e»").unwrap(), ["a b", "c d", "e"]);
        assert_eq!(words(r#""a \"b\" \n" c\"d \\"#).unwrap(), [r#"a "b" \n"#, "c\"d", r"\"]);
        assert_eq!(words("größe 🍞").unwrap(), ["größe", "🍞"]);
        assert_eq!(words("\"\"").unwrap(), [""]);
    }

    #[test]
    fn rejects_broken_quotes() {
        assert!(matches!(words("a\"b"), Err(ArgumentParsingError::UnexpectedQuoteError { quote: '"' })));
        assert!(matches!(
            words("\"a"),
            Err(ArgumentParsingError::ExpectedClosingQuoteError { close_quote: '"' })
        ));
        assert!(matches!(
            words("\"a\"b"),
            Err(ArgumentParsingError::InvalidEndOfQuotedStringError { char: 'b' })
        ));
        assert!(matches!(
            words("“a"),
            Err(ArgumentParsingError::ExpectedClosingQuoteError { close_quote: '”' })
        ));
    }

    #[test]
    fn reads_and_undoes() {
        let mut view = StringView::new("!ping  1 2");
        assert!(view.skip_string("!") && !view.skip_string("!"));
        assert_eq!(view.get_word(), "ping");
        assert!(view.skip_ws());
        assert_eq!(view.read_rest(), "1 2");
        assert!(view.eof());
        view.undo();
        assert_eq!(view.current(), Some('1'));
    }
}
