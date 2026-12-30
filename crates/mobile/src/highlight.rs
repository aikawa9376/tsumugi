//! Code coloured by what its words are, from a lexer that knows the shape of
//! a language family rather than each language's grammar: comments, strings,
//! numbers and keywords.

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TokenKind {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
    /// A name that begins in upper case.
    Type,
    /// A line a diff adds.
    Added,
    /// A line a diff removes.
    Removed,
}

/// A piece of code. Taken in order, the pieces make the code again.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
}
/// Keep the exported types local to the UniFFI crate.
#[uniffi::export]
pub fn highlight(text: String, language: Option<String>) -> Vec<Token> {
    tsumugi_model::highlight::highlight(text, language)
        .into_iter()
        .map(|token| Token {
            kind: match token.kind {
                tsumugi_model::highlight::TokenKind::Plain => TokenKind::Plain,
                tsumugi_model::highlight::TokenKind::Comment => TokenKind::Comment,
                tsumugi_model::highlight::TokenKind::String => TokenKind::String,
                tsumugi_model::highlight::TokenKind::Number => TokenKind::Number,
                tsumugi_model::highlight::TokenKind::Keyword => TokenKind::Keyword,
                tsumugi_model::highlight::TokenKind::Type => TokenKind::Type,
                tsumugi_model::highlight::TokenKind::Added => TokenKind::Added,
                tsumugi_model::highlight::TokenKind::Removed => TokenKind::Removed,
            },
            text: token.text,
        })
        .collect()
}

#[cfg(test)]
mod tests;
