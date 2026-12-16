//! The token stream: one fixed vocabulary, byte spans preserved.
//!
//! Labels are language-neutral (see `rust_lex.pest`). A different language
//! supplies its own `.pest` file that fills the SAME variants, so the state
//! machine in `structure` never learns about syntax.

use pest::Parser;
use pest_derive::Parser;

#[derive(Parser)]
#[grammar = "src/rust_lex.pest"]
struct RustLexer;

/// Which token a span is. Deliberately language-neutral.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    LineComment,
    BlockComment,
    /// Any string spelling: plain, byte, raw, raw-byte.
    StringLit,
    CharLit,
    Ident,
    /// `r#fn` - a keyword spelled as a raw identifier.
    RawIdent,
    /// Exactly one character, never merged: merging an arrow's tail into a
    /// closer is what broke the generic-list balancing.
    Punct,
    /// A raw string with more `#` than the grammar bounds. Never accepted: the
    /// tokenizer turns it into a refusal.
    UnsupportedRawString,
    Whitespace,
}

/// A half-open byte range into the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.end]
    }
}

/// One token: its kind, where it sits, and the line it starts on (1-based).
#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub line: usize,
}

impl Token {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        self.span.text(source)
    }

    /// A punct with exactly this spelling (always one character: never merged).
    pub fn is_punct(&self, source: &str, spelling: &str) -> bool {
        self.kind == TokenKind::Punct && self.text(source) == spelling
    }

    /// An identifier with this spelling.
    pub fn is_ident(&self, source: &str, name: &str) -> bool {
        matches!(self.kind, TokenKind::Ident | TokenKind::RawIdent) && self.text(source) == name
    }

    /// Trivia: whitespace and comments. The state machine skips these.
    pub fn is_trivia(&self) -> bool {
        matches!(
            self.kind,
            TokenKind::Whitespace | TokenKind::LineComment | TokenKind::BlockComment
        )
    }
}

/// Why a source could not be tokenized. A lexical failure must never be read as
/// "no definitions": the caller turns it into a refusal.
#[derive(Debug, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub line: usize,
}

impl std::fmt::Display for LexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for LexError {}

fn kind_of(rule: Rule) -> Option<TokenKind> {
    match rule {
        Rule::line_comment => Some(TokenKind::LineComment),
        Rule::block_comment => Some(TokenKind::BlockComment),
        Rule::string_lit | Rule::raw_string | Rule::byte_string | Rule::byte_raw_string => {
            Some(TokenKind::StringLit)
        }
        // A raw string with more hashes than the grammar spells out. Kept as a
        // KIND so the tokenizer can refuse it by name: falling back to
        // `r` + puncts + a string would turn the following brace into structure
        // and hide everything after it.
        Rule::raw_string_too_many_hashes | Rule::byte_raw_string_too_many_hashes => {
            Some(TokenKind::UnsupportedRawString)
        }
        Rule::char_lit => Some(TokenKind::CharLit),
        Rule::ident => Some(TokenKind::Ident),
        Rule::raw_ident => Some(TokenKind::RawIdent),
        Rule::punct => Some(TokenKind::Punct),
        Rule::whitespace => Some(TokenKind::Whitespace),
        _ => None,
    }
}

/// Tokenize a whole source file.
///
/// An unparseable source returns `Err`, never an empty token list: "nothing
/// matched" and "no definitions" are different answers, and only the first
/// is true when the lexer failed.
pub fn tokenize(source: &str) -> Result<Vec<Token>, LexError> {
    let pairs = RustLexer::parse(Rule::file, source).map_err(|error| {
        // The rendered error already carries "line:column:"; keeping the whole
        // string means a refusal can be read without re-deriving positions.
        let rendered = error.to_string();
        let line = rendered
            .split([':', '\n'])
            .next()
            .and_then(|part| part.trim().parse::<usize>().ok())
            .unwrap_or(0);
        LexError {
            message: rendered.lines().next().unwrap_or("parse error").to_string(),
            line,
        }
    })?;
    let mut tokens = Vec::new();
    for pair in pairs {
        if pair.as_rule() != Rule::file {
            continue;
        }
        for inner in pair.into_inner() {
            let Some(kind) = kind_of(inner.as_rule()) else {
                continue;
            };
            let span = inner.as_span();
            let line = inner.line_col().0;
            if kind == TokenKind::UnsupportedRawString {
                return Err(LexError {
                    message: format!(
                        "raw string with {} hashes at line {line} - this grammar bounds the count at 8, and accepting it would turn the following brace into structure",
                        inner.as_str().matches('#').count()
                    ),
                    line,
                });
            }
            tokens.push(Token {
                kind,
                span: Span {
                    start: span.start(),
                    end: span.end(),
                },
                line,
            });
        }
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(source: &str) -> Vec<(TokenKind, &str)> {
        tokenize(source)
            .expect("tokens")
            .iter()
            .map(|token| (token.kind, token.text(source)))
            .collect()
    }

    #[test]
    fn a_nested_block_comment_is_one_token() {
        let source = "/* outer /* inner */ still */";
        assert_eq!(kinds(source), vec![(TokenKind::BlockComment, source)]);
    }

    #[test]
    fn a_brace_inside_a_raw_string_is_not_a_brace() {
        let source = "r#\"a { b \"#";
        assert_eq!(kinds(source), vec![(TokenKind::StringLit, source)]);
    }

    #[test]
    fn a_unicode_escape_char_literal_is_one_token() {
        let source = "'\\u{7B}'";
        assert_eq!(kinds(source), vec![(TokenKind::CharLit, source)]);
    }

    #[test]
    fn a_lifetime_is_a_punct_and_an_ident_not_a_char_literal() {
        let source = "'a";
        assert_eq!(
            kinds(source),
            vec![(TokenKind::Punct, "'"), (TokenKind::Ident, "a")]
        );
    }

    #[test]
    fn an_arrow_is_two_puncts_not_one() {
        let source = "->";
        assert_eq!(
            kinds(source),
            vec![(TokenKind::Punct, "-"), (TokenKind::Punct, ">")]
        );
    }
}
