//! The finite state machine over the token stream: where definitions are.
//!
//! No AST. Three questions, each answered by one linear pass plus the pest
//! structural rules - never by a hand-written brace counter, which is where
//! every previous lexer bug lived.

use pest::Parser;
use pest_derive::Parser;

use crate::lex::{tokenize, Span, Token, TokenKind};

#[derive(Parser)]
#[grammar = "src/rust_lex.pest"]
struct RustStructure;

/// What a `fn` item turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemShape {
    /// A function WITH a body: the order under test can live in here.
    Definition,
    /// `fn f(..);` - a trait or extern declaration. Not a definition, and its
    /// absence of a body must not be papered over by the next function's body.
    Declaration,
}

/// One `fn` item found in the source.
#[derive(Clone, Copy, Debug)]
pub struct Definition {
    pub name_start: usize,
    pub name_end: usize,
    pub signature_start: usize,
    /// The body's braces, when there is a body.
    pub body: Option<Span>,
    pub shape: ItemShape,
    pub line: usize,
}

/// A `fn NAME` found in the source, before the signature is read.
#[derive(Clone, Copy, Debug)]
pub struct FnSignature {
    pub start: usize,
    pub end: usize,
    pub name: Span,
    pub shape: ItemShape,
    pub line: usize,
    /// Byte offset of the opening brace, when the item has a body.
    pub body_open: Option<usize>,
}

/// Read the signature that starts at `offset` (which must point at `fn`).
///
/// Returns `None` when the token run starting there is not a signature this
/// grammar can read - the caller reports that instead of guessing.
pub fn fn_signature_at(source: &str, offset: usize) -> Option<FnSignature> {
    let tail = &source[offset..];
    let mut pairs = RustStructure::parse(Rule::fn_signature, tail).ok()?;
    let signature = pairs.next()?;
    let matched = signature.as_str();
    let shape = if matched.trim_end().ends_with(';') {
        ItemShape::Declaration
    } else {
        ItemShape::Definition
    };
    let mut name: Option<Span> = None;
    let mut body_open: Option<usize> = None;
    for pair in signature.into_inner() {
        match pair.as_rule() {
            Rule::fn_head => {
                for inner in pair.into_inner() {
                    if inner.as_rule() == Rule::ident {
                        let span = inner.as_span();
                        name = Some(Span {
                            start: offset + span.start(),
                            end: offset + span.end(),
                        });
                    }
                }
            }
            Rule::sig_tail => {
                for inner in pair.into_inner() {
                    if inner.as_rule() == Rule::brace_group {
                        body_open = Some(offset + inner.as_span().start());
                    }
                }
            }
            _ => {}
        }
    }
    let line = source[..offset].matches('\n').count() + 1;
    Some(FnSignature {
        start: offset,
        end: offset + matched.len(),
        name: name?,
        shape,
        line,
        body_open,
    })
}

/// Find every `fn NAME` (definition or declaration) with its signature.
pub fn fn_items(source: &str) -> Result<Vec<FnSignature>, String> {
    let tokens = tokenize(source).map_err(|error| error.to_string())?;
    let mut items = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !token.is_ident(source, "fn") {
            continue;
        }
        // The name may sit past whitespace and comments; skip the trivia rather
        // than requiring the literal next token to be the identifier.
        let mut name_at = index + 1;
        while tokens.get(name_at).is_some_and(|token| token.is_trivia()) {
            name_at += 1;
        }
        let Some(name) = tokens.get(name_at) else {
            continue;
        };
        if name.kind != TokenKind::Ident && name.kind != TokenKind::RawIdent {
            continue;
        }
        match fn_signature_at(source, token.span.start) {
            Some(signature) => items.push(signature),
            // A `fn` + NAME the grammar could not read is a REFUSAL, never a
            // skip: dropping the item is how a `>>`-terminated generic list
            // (which the parser could not read) left the gate green while a
            // cfg twin booted the old order. Fail-closed is the principle this
            // gate keeps re-learning.
            None => {
                let line = source[..token.span.start].matches('\n').count() + 1;
                return Err(format!(
                    "cannot read the signature of {} at line {line} - refusing rather than skipping it",
                    tokens[name_at].text(source)
                ));
            }
        }
    }
    Ok(items)
}

/// Every definition of `name` (a body, not a declaration).
pub fn fn_definitions(source: &str, name: &str) -> Result<Vec<Definition>, String> {
    let mut found = Vec::new();
    for item in fn_items(source)? {
        if item.name.text(source) == name && item.shape == ItemShape::Definition {
            found.push(Definition {
                name_start: item.name.start,
                name_end: item.name.end,
                signature_start: item.start,
                // The body's full extent: from the opening brace to the close
                // that balances it. sig_tail matched the whole group, so the
                // signature's end IS the closing brace.
                body: Some(Span {
                    start: item.body_open.ok_or_else(|| {
                        format!("{name} at line {} has a body but no brace", item.line)
                    })?,
                    end: item.end,
                }),
                shape: item.shape,
                line: item.line,
            });
        }
    }
    Ok(found)
}

/// The attribute lines attached to the item that starts at `offset`.
///
/// Walks BACKWARDS over trivia (blank lines, comments - doc comments are just
/// line comments) collecting `#[ .. ]` groups, so a cfg separated from its
/// item by other attributes or by documentation is still found.
pub fn attributes_of_item(source: &str, offset: usize) -> Vec<Span> {
    let Ok(tokens) = tokenize(source) else {
        return Vec::new();
    };
    let mut attributes = Vec::new();
    let mut index = tokens
        .iter()
        .position(|token| token.span.start >= offset)
        .unwrap_or(tokens.len());
    while index > 0 {
        index -= 1;
        let token = tokens[index];
        if token.is_trivia() {
            continue;
        }
        // Qualifier and visibility keywords sit between an attribute and the
        // item it applies to, and none of them ends the attribute block:
        // `#[cfg(..)] pub extern `"C"` fn f`, `pub(crate) async unsafe fn f`.
        // `extern` belongs here - treating it as an ordinary token made every
        // `#[cfg] pub extern `"C"` fn` report as UNGATED, which is the fail-open
        // this list was rebuilt for. A whole `pub(crate)` group is skipped as a
        // paren group below.
        if token.is_ident(source, "pub")
            || token.is_ident(source, "async")
            || token.is_ident(source, "unsafe")
            || token.is_ident(source, "extern")
            || token.is_ident(source, "const")
            || token.kind == TokenKind::StringLit
        {
            continue;
        }
        if token.is_punct(source, ")") {
            let Some(open) = group_open(&tokens, source, index) else {
                break;
            };
            index = open;
            continue;
        }
        if !token.is_punct(source, "]") {
            break;
        }
        let Some(open) = attribute_open(&tokens, source, index) else {
            break;
        };
        attributes.push(Span {
            start: tokens[open].span.start,
            end: token.span.end,
        });
        index = open;
    }
    attributes.reverse();
    attributes
}

fn group_open(tokens: &[Token], source: &str, close: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = close + 1;
    while index > 0 {
        index -= 1;
        if tokens[index].is_punct(source, ")") {
            depth += 1;
        } else if tokens[index].is_punct(source, "(") {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

/// The `#[` that opens the attribute group ending at `close`.
///
/// `#` and `[` may be separated by trivia (whitespace and comments): rustc accepts
/// `# [cfg(all())]`, so the pair is matched over the TOKEN stream rather than by
/// literal adjacency.
fn attribute_open(tokens: &[Token], source: &str, close: usize) -> Option<usize> {
    let mut index = close;
    while index > 0 {
        index -= 1;
        let token = tokens[index];
        if token.is_punct(source, "[") {
            let mut previous = index;
            while previous > 0 {
                previous -= 1;
                if tokens[previous].is_trivia() {
                    continue;
                }
                return tokens[previous].is_punct(source, "#").then_some(previous);
            }
            return None;
        }
    }
    None
}

/// True when the attribute group is a cfg / cfg_attr gate.
///
/// Decided over the TOKEN stream, not over a literal prefix: `#[cfg (x)]`, a
/// `cfg` followed by a newline, and `#[cfg_attr (x)]` are all gates, and a prefix
/// test read every one of them as ungated.
pub fn is_cfg_attribute(text: &str) -> bool {
    let Ok(tokens) = tokenize(text) else {
        return false;
    };
    let mut significant = tokens.iter().filter(|token| !token.is_trivia());
    // '#', '[', then the name.
    let sequence: Vec<&Token> = significant.by_ref().take(3).collect();
    if sequence.len() < 3 {
        return false;
    }
    if !sequence[0].is_punct(text, "#") || !sequence[1].is_punct(text, "[") {
        return false;
    }
    let name = sequence[2].text(text);
    if name != "cfg" && name != "cfg_attr" {
        return false;
    }
    // The name must be followed by a parenthesised argument list.
    significant
        .find(|token| !token.is_trivia())
        .is_some_and(|token| token.is_punct(text, "("))
}
