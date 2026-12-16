//! The contract: the example runs the order the docs teach, once, from run_app.
//!
//! Four facts, all measured over the token stream (never over raw text):
//!
//! 1. `EXAMPLE` runs the four steps in the documented order and defines exactly
//!    one unconditional `fn boot_app`;
//! 2. `ENTRY` defines exactly one unconditional `fn run_app`, whose body calls
//!    `boot_app` itself and names none of the four steps;
//! 3. `run_app` calls `App.render()` exactly once, as text, never inside a
//!    string literal;
//! 4. every documentation page that shows the order shows the SAME order.
//! 5. the justfile's `ci` wiring is checked from just's own JSON dump (in
//!    `wiring`), never from justfile text.
//!
//! A lexing failure is never read as "no definitions": it is a refusal.

use std::collections::BTreeMap;
use std::path::Path;

use crate::lex::{tokenize, Token, TokenKind};
use crate::structure::{attributes_of_item, fn_definitions, is_cfg_attribute};

/// The four steps, in the only order that works. `with_component` is the step
/// the broken order was missing entirely, which is why this compares sequences.
pub const STEPS: [&str; 4] = [
    "use_component",
    "with_component",
    "init_runtime",
    "store_initial_vnode",
];

/// The example: the executable side of the contract.
pub const EXAMPLE: &str = "examples/website/src/bootstrap.rs";

/// The entry point: the order is delegated to, not re-inlined here.
pub const ENTRY: &str = "examples/website/src/lib.rs";

/// The function in the example whose body carries the order.
pub const BOOT_FN: &str = "boot_app";

/// The function in the entry point.
pub const ENTRY_FN: &str = "run_app";

/// A page whose bootstrap block could not be tokenized. Counted as a page (it
/// did not lose its block) but never compared: the refusal is reported once.
pub const UNREADABLE_PAGE: &str = "(unreadable)";

/// How many documentation pages carry a bootstrap block.
pub const EXPECTED_DOC_PAGES: usize = 2;

/// Steps `run_app` must NOT call: calling one means the order was re-inlined.
pub const ENTRY_FORBIDDEN: [&str; 5] = [
    "use_component",
    "with_component",
    "init_runtime",
    "store_initial_vnode",
    "mount_vnode_to_app",
];

/// What the entry point looks like, read without running it.
#[derive(Clone, Debug, Default)]
pub struct EntryFacts {
    pub run_app_definitions: usize,
    pub cfg_attributes: Vec<String>,
    pub calls_boot_app: bool,
    pub forbidden_calls: Vec<String>,
    pub render_count: usize,
}

/// The outcome of a whole --check run.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub problems: Vec<String>,
    pub sequences: BTreeMap<String, String>,
}

fn significant(tokens: &[Token], mut index: usize) -> Option<usize> {
    while index < tokens.len() {
        if !tokens[index].is_trivia() {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// True when the token at `index` starts a CALL of `name`.
///
/// A call is the identifier, then optionally a turbofish (`::<A, B>`), then an
/// open paren. Tokens make this exact: `reboot_app` is a different identifier
/// and a step named in a comment is not an identifier at all.
fn is_call(source: &str, tokens: &[Token], index: usize, name: &str) -> bool {
    if !tokens[index].is_ident(source, name) {
        return false;
    }
    let Some(mut cursor) = significant(tokens, index + 1) else {
        return false;
    };
    if tokens[cursor].is_punct(source, ":") {
        let Some(after) = significant(tokens, cursor + 1) else {
            return false;
        };
        if tokens[after].is_punct(source, ":") {
            let Some(open) = significant(tokens, after + 1) else {
                return false;
            };
            if !tokens[open].is_punct(source, "<") {
                return false;
            }
            let mut depth = 0usize;
            let mut at = open;
            while at < tokens.len() {
                if tokens[at].is_punct(source, "<") {
                    depth += 1;
                } else if tokens[at].is_punct(source, ">") {
                    depth -= 1;
                    if depth == 0 {
                        match significant(tokens, at + 1) {
                            Some(next) => {
                                cursor = next;
                                break;
                            }
                            None => return false,
                        }
                    }
                }
                at += 1;
            }
        } else {
            return false;
        }
    }
    tokens[cursor].is_punct(source, "(")
}

/// True when the token at `index` is being DEFINED (`fn name`), not called.
fn is_definition_site(source: &str, tokens: &[Token], index: usize) -> bool {
    let mut back = index;
    while back > 0 {
        back -= 1;
        if tokens[back].is_trivia() {
            continue;
        }
        return tokens[back].is_ident(source, "fn");
    }
    false
}

/// Count occurrences of `App.render()` as a call chain.
fn render_count(source: &str, tokens: &[Token]) -> usize {
    let mut count = 0;
    for index in 0..tokens.len() {
        if !tokens[index].is_ident(source, "App") {
            continue;
        }
        let Some(dot) = significant(tokens, index + 1) else {
            continue;
        };
        if !tokens[dot].is_punct(source, ".") {
            continue;
        }
        let Some(method) = significant(tokens, dot + 1) else {
            continue;
        };
        if !tokens[method].is_ident(source, "render") {
            continue;
        }
        let Some(open) = significant(tokens, method + 1) else {
            continue;
        };
        if tokens[open].is_punct(source, "(") {
            count += 1;
        }
    }
    count
}

/// The ordered, de-duplicated steps of a region, plus any duplicates.
pub fn order_of(source: &str) -> Result<(Vec<&'static str>, Vec<&'static str>), String> {
    let tokens = tokenize(source).map_err(|error| error.to_string())?;
    let mut order: Vec<&'static str> = Vec::new();
    let mut duplicates: Vec<&'static str> = Vec::new();
    for index in 0..tokens.len() {
        if tokens[index].kind != TokenKind::Ident {
            continue;
        }
        let text = tokens[index].text(source);
        let Some(step) = STEPS.iter().find(|step| **step == text) else {
            continue;
        };
        if is_definition_site(source, &tokens, index) || !is_call(source, &tokens, index, text) {
            continue;
        }
        if order.contains(step) {
            if !duplicates.contains(step) {
                duplicates.push(step);
            }
            continue;
        }
        order.push(step);
    }
    Ok((order, duplicates))
}

/// The steps rendered for a human and for --list.
pub fn render_sequence(order: &[&'static str]) -> String {
    if order.is_empty() {
        return "(none)".to_string();
    }
    order.join(" -> ")
}

/// Everything about the entry point that can be read without running it.
pub fn entry_facts(source: &str) -> Result<EntryFacts, String> {
    let definitions = fn_definitions(source, ENTRY_FN)?;
    let mut facts = EntryFacts {
        run_app_definitions: definitions.len(),
        ..EntryFacts::default()
    };
    for definition in &definitions {
        for attribute in attributes_of_item(source, definition.signature_start) {
            let text = attribute.text(source);
            if is_cfg_attribute(text) {
                facts.cfg_attributes.push(text.to_string());
            }
        }
    }
    let Some(definition) = definitions.first() else {
        return Ok(facts);
    };
    // The body span is the brace pair; the ITEM is what this reads, so the
    // slice runs to the closing brace of that pair.
    let body = match definition.body {
        Some(span) => &source[span.start..span.end],
        None => "",
    };
    let tokens = tokenize(body).map_err(|error| error.to_string())?;
    // A nested `fn boot_app(..) { .. }` is a DEFINITION, not a call: without
    // this filter an entry point that never calls the bootstrap passed, because
    // the scan matched the definition's own name.
    facts.calls_boot_app = (0..tokens.len()).any(|index| {
        is_call(body, &tokens, index, BOOT_FN) && !is_definition_site(body, &tokens, index)
    });
    for step in ENTRY_FORBIDDEN {
        if (0..tokens.len()).any(|index| {
            is_call(body, &tokens, index, step) && !is_definition_site(body, &tokens, index)
        }) {
            facts.forbidden_calls.push(step.to_string());
        }
    }
    facts.render_count = render_count(body, &tokens);
    Ok(facts)
}

fn definition_problems(label: &str, source: &str, name: &str) -> Vec<String> {
    let definitions = match fn_definitions(source, name) {
        Ok(found) => found,
        Err(error) => return vec![format!("{label}: cannot read {name} - {error}")],
    };
    let attributes: Vec<String> = definitions
        .iter()
        .filter_map(|definition| {
            attributes_of_item(source, definition.signature_start)
                .into_iter()
                .find(|attribute| is_cfg_attribute(attribute.text(source)))
                .map(|attribute| {
                    let text = attribute.text(source);
                    format!(
                        "line {}: {}",
                        definition.line,
                        text.lines().next().unwrap_or(text).trim()
                    )
                })
        })
        .collect();
    // Boot_app and run_app share ONE implementation: two copies of this rule is
    // how the second one gets weakened without anyone noticing.
    single_definition_problems(label, name, definitions.len(), &attributes)
}

/// The shared "exactly one unconditional definition" rule.
pub fn single_definition_problems(
    label: &str,
    name: &str,
    definitions: usize,
    cfg_attributes: &[String],
) -> Vec<String> {
    let mut problems = Vec::new();
    if definitions != 1 {
        problems.push(format!(
            "{label}: {definitions} definition(s) of {name} - exactly one is required; a cfg-gated twin is a second lane this gate cannot read"
        ));
    }
    for attribute in cfg_attributes {
        problems.push(format!(
            "{label}: {name} {attribute} - a cfg twin is a second lane this gate cannot read; only cfg / cfg_attr are refused, other attributes are fine"
        ));
    }
    problems
}

/// Rust code fences in a markdown document.
///
/// Only a fence whose info string is rust / rs is read (any metadata after a
/// comma is allowed); `````` and `~~~` both open one. An UNTERMINATED fence is
/// an error, not a silently truncated document - the same fail-closed rule the
/// rest of this gate follows.
pub fn rust_code_blocks(markdown: &str) -> Result<Vec<String>, String> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in markdown.lines() {
        let stripped = line.trim();
        let opens = stripped.starts_with("\u{60}\u{60}\u{60}") || stripped.starts_with("~~~");
        let marker = if stripped.starts_with("\u{60}\u{60}\u{60}") {
            "\u{60}\u{60}\u{60}"
        } else {
            "~~~"
        };
        match current.as_mut() {
            None => {
                if opens {
                    let info = stripped.trim_start_matches(marker).trim();
                    let language = info.split([',', ' ']).next().unwrap_or("");
                    if language == "rust" || language == "rs" {
                        current = Some(Vec::new());
                    }
                }
            }
            Some(lines) => {
                if stripped == marker {
                    blocks.push(lines.join("\n"));
                    current = None;
                } else {
                    lines.push(line);
                }
            }
        }
    }
    if current.is_some() {
        return Err("unterminated fence - the rest of the document was swallowed".to_string());
    }
    Ok(blocks)
}

/// Read every documentation page that shows a bootstrap block.
fn doc_sequences(root: &Path) -> (BTreeMap<String, String>, Vec<String>) {
    let mut sequences = BTreeMap::new();
    let mut problems = Vec::new();
    let mut stack = vec![root.join("docs")];
    let mut pages: Vec<std::path::PathBuf> = Vec::new();
    while let Some(path) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                pages.push(path);
            }
        }
    }
    pages.sort();
    for page in pages {
        let Ok(text) = std::fs::read_to_string(&page) else {
            continue;
        };
        let blocks: Vec<String> = match rust_code_blocks(&text) {
            Ok(blocks) => blocks,
            Err(error) => {
                problems.push(format!("{page:?}: {error}"));
                continue;
            }
        };
        let label = page
            .strip_prefix(root)
            .unwrap_or(&page)
            .to_string_lossy()
            .replace('\\', "/");
        // A rust fence that cannot be tokenized is a REFUSAL, not a skip: the
        // same rule as fn_items. Skipping it would let a page carry an
        // unreadable block next to a good one and still measure green.
        //
        // The page is then recorded as present-but-unreadable and NOT compared:
        // re-reading it in the join would report a second, wrong problem, and
        // dropping it from the corpus would report a third ("a page that lost
        // its block") when the page lost nothing - one accurate refusal, not a
        // cascade of three.
        let mut blocks: Vec<String> = blocks;
        let mut unreadable = false;
        blocks.retain(|block| match order_of(block) {
            Ok((order, _)) => !order.is_empty(),
            Err(error) => {
                problems.push(format!(
                    "{label}: cannot read a rust block in this page - {error}"
                ));
                unreadable = true;
                false
            }
        });
        if unreadable {
            sequences.insert(label, UNREADABLE_PAGE.to_string());
            continue;
        }
        if blocks.is_empty() {
            continue;
        }
        match order_of(&blocks.join("\n")) {
            Ok((order, duplicates)) => {
                if !duplicates.is_empty() {
                    problems.push(format!(
                        "{label}: step(s) {} appear more than once across this page's joined rust blocks",
                        duplicates.join(", ")
                    ));
                }
                sequences.insert(label, render_sequence(&order));
            }
            Err(error) => problems.push(format!(
                "{label}: cannot read the bootstrap block - {error}"
            )),
        }
    }
    problems.extend(corpus_size_problems(sequences.len(), &sequences));
    (sequences, problems)
}

/// The corpus-size refusal, as its own function so a self-test can call it.
///
/// A page that stops showing a block silently leaves the corpus; measuring only
/// the pages that REMAIN would then stay green forever. The expected count is
/// pinned, and a mismatch names what was found.
pub fn corpus_size_problems(found: usize, pages: &BTreeMap<String, String>) -> Vec<String> {
    if found == EXPECTED_DOC_PAGES {
        return Vec::new();
    }
    vec![format!(
        "docs corpus: {} page(s) show a bootstrap block, expected {} (found: {}) - a page that lost its block is a page this gate stopped checking",
        found,
        EXPECTED_DOC_PAGES,
        if pages.is_empty() {
            "none".to_string()
        } else {
            pages.keys().cloned().collect::<Vec<_>>().join(", ")
        }
    )]
}

/// The Rust half of the gate: the example, the entry point, and the docs.
pub(crate) fn check_corpus(root: &Path) -> Report {
    let mut report = Report::default();
    let mut problems = Vec::new();

    let example_path = root.join(EXAMPLE);
    let example_order = match std::fs::read_to_string(&example_path) {
        Ok(source) => {
            problems.extend(definition_problems(EXAMPLE, &source, BOOT_FN));
            let body = fn_definitions(&source, BOOT_FN)
                .ok()
                .and_then(|found| found.first().and_then(|item| item.body))
                .map(|span| span.text(&source).to_string());
            match body {
                Some(body) => match order_of(&body) {
                    Ok((order, duplicates)) => {
                        if !duplicates.is_empty() {
                            problems.push(format!(
                                "{EXAMPLE}: step(s) {} appear more than once - the bootstrap must run each step exactly once",
                                duplicates.join(", ")
                            ));
                        }
                        let missing: Vec<&str> = STEPS
                            .iter()
                            .copied()
                            .filter(|step| !order.contains(step))
                            .collect();
                        if !missing.is_empty() {
                            problems
                                .push(format!("{EXAMPLE}: missing step(s) {}", missing.join(", ")));
                        }
                        report
                            .sequences
                            .insert(EXAMPLE.to_string(), render_sequence(&order));
                        order
                    }
                    Err(error) => {
                        problems.push(format!("{EXAMPLE}: cannot read {BOOT_FN} - {error}"));
                        Vec::new()
                    }
                },
                None => {
                    problems.push(format!(
                        "{EXAMPLE}: no body for {BOOT_FN} - the order under test is not there to measure"
                    ));
                    Vec::new()
                }
            }
        }
        Err(error) => {
            problems.push(format!("{EXAMPLE}: {error}"));
            Vec::new()
        }
    };

    match std::fs::read_to_string(root.join(ENTRY)) {
        Ok(source) => match entry_facts(&source) {
            Ok(facts) => {
                report.sequences.insert(
                    format!("{ENTRY} (run_app)"),
                    format!(
                        "boot_app={} render={} forbidden={:?}",
                        facts.calls_boot_app, facts.render_count, facts.forbidden_calls
                    ),
                );
                problems.extend(single_definition_problems(
                    ENTRY,
                    ENTRY_FN,
                    facts.run_app_definitions,
                    &facts.cfg_attributes,
                ));
                if !facts.calls_boot_app {
                    problems.push(format!(
                        "{ENTRY}: {ENTRY_FN} never calls {BOOT_FN} - the entry point must run the documented bootstrap itself, not through a look-alike helper (reboot_app / legacy_boot_app) and not through a helper nothing calls"
                    ));
                }
                if !facts.forbidden_calls.is_empty() {
                    problems.push(format!(
                        "{ENTRY}: {ENTRY_FN} names {} - the bootstrap order belongs to {BOOT_FN}; re-inlining it here is how the old sequence comes back",
                        facts.forbidden_calls.join(", ")
                    ));
                }
                if facts.render_count != 1 {
                    problems.push(format!(
                        "{ENTRY}: {ENTRY_FN} calls App.render() {} time(s), expected exactly 1 (the closure handed to the bootstrap; a second render kept for the mount is the pre-#217 shape)",
                        facts.render_count
                    ));
                }
            }
            Err(error) => problems.push(format!("{ENTRY}: cannot read {ENTRY_FN} - {error}")),
        },
        Err(error) => problems.push(format!("{ENTRY}: {error}")),
    }

    let (doc_sequences, doc_problems) = doc_sequences(root);
    problems.extend(doc_problems);
    for (label, sequence) in &doc_sequences {
        report.sequences.insert(label.clone(), sequence.clone());
        if sequence == UNREADABLE_PAGE {
            continue;
        }
        if let Some(example) = report.sequences.get(EXAMPLE) {
            if sequence != example {
                problems.push(format!(
                    "{label}: bootstrap order is {sequence} but {EXAMPLE} runs {example} - the docs teach an order the example does not follow"
                ));
            }
        }
    }

    let _ = example_order;
    report.problems = problems;
    report
}

/// The whole gate: the Rust contract plus the justfile wiring, which is read
/// from just's own dump in `wiring`.
pub fn check(root: &Path) -> Report {
    let mut report = check_corpus(root);
    report
        .problems
        .extend(crate::wiring::wiring_problems_at(root));
    report
}
