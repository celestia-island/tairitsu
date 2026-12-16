//! The self-test: every hole a review round measured, pinned as a case.
//!
//! A shape that shrinks without the count moving is a self-test that silently
//! stopped covering something, so the count is pinned (the same discipline the
//! merge gate uses for its own assertion list).

use crate::gate::{
    corpus_size_problems, entry_facts, order_of, rust_code_blocks, single_definition_problems,
    EntryFacts,
};
use crate::lex::{tokenize, TokenKind};
use crate::structure::{attributes_of_item, fn_definitions, is_cfg_attribute, ItemShape};
use crate::wiring::{
    parse_dump, parse_just_version, print_wiring_from_graph, resolve_just_in, version_problem,
    wiring_problems_from_graph, WIRING_COMMAND, WIRING_RECIPE,
};

/// How many assertions `selftest` runs.
pub const EXPECTED_SELFTEST_ASSERTIONS: usize = 104;

type Failures = Vec<String>;

struct Checker {
    failures: Failures,
    asserted: usize,
}

impl Checker {
    fn new() -> Self {
        Self {
            failures: Vec::new(),
            asserted: 0,
        }
    }

    fn eq<T: PartialEq + std::fmt::Debug>(&mut self, name: &str, actual: T, wanted: T) {
        self.asserted += 1;
        if actual != wanted {
            self.failures
                .push(format!("{name}: got {actual:?}, wanted {wanted:?}"));
        }
    }

    fn yes(&mut self, name: &str, actual: bool) {
        self.eq(name, actual, true);
    }

    fn refused(&mut self, name: &str, outcome: Result<(), String>, expected: &str) {
        self.asserted += 1;
        match outcome {
            Ok(()) => self.failures.push(format!(
                "{name}: was accepted, expected a refusal containing {expected:?}"
            )),
            Err(message) if !message.contains(expected) => self.failures.push(format!(
                "{name}: refused with {message:?}, expected it to contain {expected:?}"
            )),
            Err(_) => {}
        }
    }
}

/// Run every pinned shape. Returns the assertion count, or the failures.
pub fn selftest() -> Result<usize, Failures> {
    let mut check = Checker::new();

    // -- the lexer: one token per literal, whatever its spelling -------------
    let nested = "/* outer /* inner */ still */";
    check.eq(
        "a nested block comment is ONE token",
        tokenize(nested).map(|t| t.len()),
        Ok(1),
    );
    let raw = "r#\"a { b \"#";
    check.eq(
        "a raw string with a brace is ONE token",
        tokenize(raw).map(|t| t.len()),
        Ok(1),
    );
    let escaped = "\"a \\\" } b\"";
    check.eq(
        "a brace after an escaped quote stays inside the string",
        tokenize(escaped).map(|t| t.len()),
        Ok(1),
    );
    check.eq(
        "a unicode escape char literal is ONE token",
        tokenize("'\\u{7B}'").map(|t| t.len()),
        Ok(1),
    );
    check.eq(
        "a lifetime is a punct plus an ident, not a char literal",
        tokenize("'a").map(|t| t.iter().map(|token| token.kind).collect::<Vec<_>>()),
        Ok(vec![TokenKind::Punct, TokenKind::Ident]),
    );
    check.eq(
        "an arrow is two puncts, never one merged token",
        tokenize("->").map(|t| t.len()),
        Ok(2),
    );

    // -- definitions versus declarations --------------------------------------
    let trait_decl = "fn boot_app(x: u32) -> u32;\nfn other() { let _ = 1; }";
    check.eq(
        "a trait declaration is not a definition (and does not borrow the next body)",
        fn_definitions(trait_decl, "boot_app").map(|found| found.len()),
        Ok(0),
    );
    let arrow_inline = "pub fn boot_app<F: FnMut() -> u32>(h: u32) { mount(1); }";
    check.eq(
        "an inline -> bound is part of the generic list",
        fn_definitions(arrow_inline, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    let where_arrow = "fn boot_app<T>(t: T) -> Vec<u8> where T: Fn() -> u32 { } ";
    check.eq(
        "a where clause with an arrow",
        fn_definitions(where_arrow, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    let shift = "fn boot_app<const N: usize>() -> [u8; { 8 >> 1 }] { } ";
    check.eq(
        "a shift inside a const generic",
        fn_definitions(shift, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    let ge = "fn boot_app<const B: bool>() -> [u8; { if 1 >= 0 { 1 } else { 2 } }] { } ";
    check.eq(
        "a >= inside a const generic expression",
        fn_definitions(ge, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    let nested_generic = "fn boot_app<H: Host<VNode>, R>(h: H, r: R) -> Result<Booted> { x } ";
    check.eq(
        "a nested generic list with a return type",
        fn_definitions(nested_generic, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    let const_cmp = "fn boot_app<const N: usize>() -> [u8; { 1 > 0 }] { } ";
    check.eq(
        "a > inside a const generic expression",
        fn_definitions(const_cmp, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    let twins = "fn boot_app() { } fn boot_app() { } ";
    check.eq(
        "two definitions on ONE line are two definitions",
        fn_definitions(twins, "boot_app").map(|found| found.len()),
        Ok(2),
    );
    let gated_twin =
        "#[cfg(not(target_family = \"wasm\"))]\npub fn boot_app<F: FnMut() -> u32>(f: F) { }\n";
    check.eq(
        "a cfg twin with an arrow bound still parses as one definition",
        fn_definitions(gated_twin, "boot_app").map(|found| found.len()),
        Ok(1),
    );

    // -- attributes -----------------------------------------------------------
    let cfg = "#[cfg(not(target_family = \"wasm\"))]\nfn boot_app() { }\n";
    let found = fn_definitions(cfg, "boot_app").expect("definitions");
    let attributes = attributes_of_item(cfg, found[0].signature_start);
    check.yes(
        "a cfg directly above the item is attached to it",
        attributes
            .iter()
            .any(|span| is_cfg_attribute(span.text(cfg))),
    );
    let buried = "#[allow(dead_code)]\n#[inline]\n#[doc = \"d\"]\n#[cfg(target_family = \"wasm\")]\nfn boot_app() { }\n";
    let found = fn_definitions(buried, "boot_app").expect("definitions");
    let attributes = attributes_of_item(buried, found[0].signature_start);
    check.yes(
        "a cfg buried behind other attributes is still attached",
        attributes
            .iter()
            .any(|span| is_cfg_attribute(span.text(buried))),
    );
    let commented = "// never #[cfg(target_family = \"wasm\")] here\nfn boot_app() { }\n";
    let found = fn_definitions(commented, "boot_app").expect("definitions");
    check.eq(
        "a cfg spelling inside a comment is not an attribute",
        attributes_of_item(commented, found[0].signature_start).len(),
        0,
    );
    let body_attr = "fn boot_app() { let _ = 1; } // #[cfg(x)]\n";
    let found = fn_definitions(body_attr, "boot_app").expect("definitions");
    check.eq(
        "a cfg spelling inside a trailing comment is not an attribute",
        attributes_of_item(body_attr, found[0].signature_start).len(),
        0,
    );

    // Visibility sits between the attribute and the `fn`, and so does a whole
    // `pub(crate)` group: a version that stopped at `pub` reported every
    // "#[cfg(..)] pub fn" as unconditional, which is a fail-OPEN.
    let pub_gated = "#[cfg(target_family = \"wasm\")]\npub fn boot_app() { }\n";
    let found = fn_definitions(pub_gated, "boot_app").expect("definitions");
    check.yes(
        "a cfg above `pub fn` is still attached",
        attributes_of_item(pub_gated, found[0].signature_start)
            .iter()
            .any(|span| is_cfg_attribute(span.text(pub_gated))),
    );
    let pub_crate_gated = "#[cfg(target_family = \"wasm\")]\npub(crate) fn boot_app() { }\n";
    let found = fn_definitions(pub_crate_gated, "boot_app").expect("definitions");
    check.yes(
        "a cfg above `pub(crate) fn` is still attached",
        attributes_of_item(pub_crate_gated, found[0].signature_start)
            .iter()
            .any(|span| is_cfg_attribute(span.text(pub_crate_gated))),
    );
    let pub_async = "#[cfg(target_family = \"wasm\")]\npub async unsafe fn boot_app() { }\n";
    let found = fn_definitions(pub_async, "boot_app").expect("definitions");
    check.yes(
        "a cfg above qualifier keywords is still attached",
        attributes_of_item(pub_async, found[0].signature_start)
            .iter()
            .any(|span| is_cfg_attribute(span.text(pub_async))),
    );
    // -- the order over a body ------------------------------------------------
    let ordered = "let component_id = runtime::use_component(render); let vnode = runtime::with_component(component_id, render); init_runtime(root); runtime::store_initial_vnode(component_id, vnode);";
    let (order, duplicates) = order_of(ordered).expect("order");
    check.eq("the documented order reads as documented", order.len(), 4);
    check.eq("and has no duplicate step", duplicates.len(), 0);
    let broken = "let vnode = render(); init_runtime(root); let id = use_component(render); store_initial_vnode(id, vnode);";
    let (order, _) = order_of(broken).expect("order");
    check.yes(
        "the broken order is not the documented one",
        order.len() == 3,
    );
    check.yes(
        "a step named in a comment is not a call",
        order_of("// use_component(x) first\nlet v = 1;")
            .map(|(order, _)| order.is_empty())
            .unwrap_or(false),
    );
    check.yes(
        "a step spelled inside a string is not a call",
        order_of("let s = \"use_component(x)\";")
            .map(|(order, _)| order.is_empty())
            .unwrap_or(false),
    );
    check.eq(
        "a step DEFINITION is not a call",
        order_of("fn init_runtime(root: u64) { let _ = root; }")
            .map(|(order, _)| order.len())
            .unwrap_or(usize::MAX),
        0,
    );
    check.yes(
        "a duplicated step is reported",
        order_of("use_component(a); with_component(id, f); use_component(b);")
            .map(|(_, duplicates)| duplicates == vec!["use_component"])
            .unwrap_or(false),
    );

    // A brace spelled inside a comment or a string must not end the body: the
    // structural groups consume literals and comments as units, and this is the
    // shape that caught a version which matched raw characters instead.
    let brace_in_comment = "fn run_app() { let _ = boot_app(h, || App.render())?; /* note } */ let _a = App.render(); }";
    let facts = entry_facts(brace_in_comment).expect("facts");
    check.eq(
        "a } inside a comment does not end the body",
        facts.render_count,
        2,
    );
    let brace_in_string = "fn run_app() { let _b = \"}\"; let _ = boot_app(h, || App.render())?; let _a = App.render(); }";
    check.eq(
        "a } inside a string does not end the body",
        entry_facts(brace_in_string).expect("facts").render_count,
        2,
    );
    let nested_comment_body = "fn run_app() { let _ = boot_app(h, || App.render())?; /* outer /* inner } */ } */ let _a = App.render(); }";
    check.eq(
        "a nested comment holding a brace does not end the body",
        entry_facts(nested_comment_body)
            .expect("facts")
            .render_count,
        2,
    );
    // -- the entry point ------------------------------------------------------
    let entry = "pub fn run_app() -> Result<()> { let mut host = platform_host()?; let _ = bootstrap::boot_app(&mut host, || App.render())?; Ok(()) }";
    let facts: EntryFacts = entry_facts(entry).expect("entry facts");
    check.yes(
        "a delegating entry point calls boot_app",
        facts.calls_boot_app,
    );
    check.eq("and renders exactly once", facts.render_count, 1);
    check.eq("and names no step", facts.forbidden_calls.len(), 0);
    let look_alike = "pub fn run_app() -> Result<()> { let _ = bootstrap::reboot_app(&mut host, || App.render())?; Ok(()) }";
    check.yes(
        "a reboot_app look-alike is not the bootstrap call",
        !entry_facts(look_alike).expect("facts").calls_boot_app,
    );
    let turbofish = "pub fn run_app() -> Result<()> { let _ = bootstrap::boot_app::<_, _>(&mut host, || App.render())?; Ok(()) }";
    check.yes(
        "a turbofish call is still a call",
        entry_facts(turbofish).expect("facts").calls_boot_app,
    );
    let replayed = "pub fn run_app() -> Result<()> { let vnode = App.render(); let _ = tairitsu_vdom::use_component(|| App.render()); Ok(()) }";
    let facts = entry_facts(replayed).expect("facts");
    check.yes(
        "an entry point that re-inlines a step names it",
        facts.forbidden_calls.len() == 1,
    );
    check.eq("and renders twice", facts.render_count, 2);
    let in_string = "pub fn run_app() -> Result<()> { let _ = \"App.render()\"; let _ = boot_app(&mut host, || App.render())?; Ok(()) }";
    check.eq(
        "a render spelling inside a string does not count",
        entry_facts(in_string).expect("facts").render_count,
        1,
    );
    let uncalled = "fn start() { let _ = boot_app(&mut host, || App.render())?; } pub fn run_app() -> Result<()> { Ok(()) }";
    check.yes(
        "a boot_app call in an uncalled helper does not satisfy the entry point",
        !entry_facts(uncalled).expect("facts").calls_boot_app,
    );
    let hoisted = "pub fn run_app() -> Result<()> { let render = || App.render(); let _ = boot_app(&mut host, render)?; Ok(()) }";
    let facts = entry_facts(hoisted).expect("facts");
    check.yes("a hoisted render closure is accepted", facts.calls_boot_app);
    check.eq("and counted once", facts.render_count, 1);
    let same_line_twice = "pub fn run_app() -> Result<()> { let _ = boot_app(&mut host, || { App.render(); App.render() })?; Ok(()) }";
    check.eq(
        "two renders on ONE line are two renders",
        entry_facts(same_line_twice).expect("facts").render_count,
        2,
    );
    let shape =
        "pub fn run_app() -> Result<()> { let _ = boot_app(&mut host, || App.render())?; Ok(()) }";
    check.eq(
        "a definition with a body is a Definition",
        fn_definitions(shape, "run_app").map(|found| found.first().map(|item| item.shape)),
        Ok(Some(ItemShape::Definition)),
    );

    // -- every REJECTION needs a shape that reds when it is made constant-false --
    // A gate whose whole purpose is refusing is only as strong as these: each
    // call below is the real function the gate uses, and each fixture is a case
    // it must refuse. Turning the rule into `if false && ..` makes that call
    // return empty, and the assertion fails.

    // The hash bound, at and past its edge. Counts up to eight are inside the
    // grammar; a ninth used to fall back to `r` + puncts + a plain string, turn
    // the following brace into structure and hide everything after it - the same
    // escape the internal-quote fix closed, one level out. It is a REFUSAL now.
    for (source, label) in [
        (
            "r#\"a \" } b\"#",
            "a raw string with an internal quote is ONE token",
        ),
        (
            "r##\"a #\" } b\"##",
            "a raw string with hashes inside is ONE token",
        ),
        (
            "r########\"a \" } b\"########",
            "a raw string at the 8-hash bound is ONE token",
        ),
        ("br\"a { b\"", "a byte string is ONE token"),
    ] {
        check.eq(label, tokenize(source).map(|t| t.len()), Ok(1));
    }
    // EVERY in-bound hash count, raw and byte: a rule dropped anywhere in 0..=8
    // used to stay green (only 0, 1 and 2 were covered).
    for count in 0..=8usize {
        let hashes = "#".repeat(count);
        // A hash count of 0 cannot carry an inner quote at all, so the body is
        // plain text; with hashes, the inner quote is body text by construction.
        let raw = if count == 0 {
            "r\"a } b\"".to_string()
        } else {
            format!("r{hashes}\"a \" }} b\"{hashes}")
        };
        check.eq(
            &format!("a raw string at {count} hashes is ONE token"),
            tokenize(&raw).map(|t| t.len()),
            Ok(1),
        );
        let byte = if count == 0 {
            "br\"a } b\"".to_string()
        } else {
            format!("br{hashes}\"a \" }} b\"{hashes}")
        };
        check.eq(
            &format!("a byte raw string at {count} hashes is ONE token"),
            tokenize(&byte).map(|t| t.len()),
            Ok(1),
        );
    }
    // Past the bound: 9, 10 and 255 are all refusals, not only 9 - a guard
    // narrowed to `count == 9` used to keep 9 tests green and reopen the
    // fail-open at 10 (round-10 S2). 255 is rustc's own ceiling. The same loop
    // pins the "past the bound is refused, not truncated" shape (an inner
    // quote plus a brace, which would otherwise close a body).
    for count in [9usize, 10, 255] {
        let hashes = "#".repeat(count);
        check.yes(
            &format!("a raw string at {count} hashes is REFUSED"),
            tokenize(&format!("r{hashes}\"a\" }} b\"{hashes}")).is_err(),
        );
        check.yes(
            &format!("a byte raw string at {count} hashes is REFUSED"),
            tokenize(&format!("br{hashes}\"a\" }} b\"{hashes}")).is_err(),
        );
    }
    check.eq(
        "an unquoted closing brace after a raw string is still a brace",
        tokenize("r#\"a \"# }").map(|t| t.iter().filter(|t| t.kind == TokenKind::Punct).count()),
        Ok(1),
    );

    // A signature the grammar cannot read (an unbalanced generic list here) must
    // REFUSE. Before this, fn_signature_at returned None and fn_items did a bare
    // continue, which dropped the item - so a >>-terminated twin left the gate
    // green while it booted the old order.
    let unreadable = "pub fn boot_app<H>>(host: H) { }";
    check.yes(
        "an unreadable signature is refused, not skipped",
        crate::structure::fn_items(unreadable).is_err(),
    );
    // a nested definition is not a call.
    let nested_def = "pub fn run_app() -> Result<()> { fn boot_app(h: &mut H) { } Ok(()) }";
    let facts = entry_facts(nested_def).expect("facts");
    check.yes(
        "a nested fn boot_app definition does not satisfy the entry point",
        !facts.calls_boot_app,
    );

    // the corpus-size refusal.
    let mut empty = std::collections::BTreeMap::new();
    check.eq(
        "a corpus below the pinned page count is refused",
        corpus_size_problems(0, &empty).len(),
        1,
    );
    empty.insert("docs/en/a.md".to_string(), "x".to_string());
    empty.insert("docs/zh-Hans/a.md".to_string(), "x".to_string());
    check.eq(
        "a corpus at the pinned count is accepted",
        corpus_size_problems(2, &empty).len(),
        0,
    );

    // -- the justfile wiring: the recipe graph comes from just's own dump ---
    // Fixture provenance: tests/fixtures/justfile.dump.json is this repo's
    // justfile as printed by just 1.59.0 (`just --dump --dump-format json`),
    // with only the top-level `source` path normalized to `justfile`.
    // MUT:wiring-fixture-baseline — the committed just dump fixture must parse
    // and satisfy the same wiring rule the repo justfile must satisfy; a schema
    // change in just's dump turns this into a refusal rather than a skipped
    // check. `--print-wiring` is derived from the same graph.
    let fixture = include_str!("../tests/fixtures/justfile.dump.json");
    let fixture_graph = match parse_dump(fixture) {
        Ok(graph) => Some(graph),
        Err(error) => {
            check
                .failures
                .push(format!("the just dump fixture must parse: {error}"));
            None
        }
    };
    check.eq(
        "the committed just dump fixture satisfies the wiring rule",
        fixture_graph
            .as_ref()
            .map(wiring_problems_from_graph)
            .unwrap_or_else(|| vec!["fixture did not parse".to_string()]),
        Vec::<String>::new(),
    );
    check.eq(
        "the committed just dump fixture renders the exact recipe --print-wiring prints",
        fixture_graph.as_ref().map(print_wiring_from_graph),
        Some(Ok(format!("{WIRING_RECIPE}:\n    {WIRING_COMMAND}\n"))),
    );
    check.eq(
        "a just version line parses into its components",
        parse_just_version("just 1.59.0\n"),
        Ok((1, 59, 0)),
    );
    check.eq(
        "just 1.53.0 is the floor this justfile parses on and is accepted",
        version_problem((1, 53, 0)),
        None,
    );
    check.yes(
        "just 1.52.9 is refused as older than 1.53.0",
        version_problem((1, 52, 9))
            .is_some_and(|problem| problem.contains("older than the minimum 1.53.0")),
    );
    check.yes(
        "just 1.15.0 is refused: the dump format is stable there but this justfile is not",
        version_problem((1, 15, 0)).is_some_and(|problem| {
            problem.contains("older than the minimum 1.53.0")
                && problem.contains("1.15.0")
                && problem.contains("Install just >= 1.53.0")
        }),
    );
    check.refused(
        "a non-version `just --version` line is refused",
        parse_just_version("just unknown").map(|_| ()),
        "just --version",
    );
    check.refused(
        "a missing just binary is refused with an install hint",
        resolve_just_in(None, Some(std::ffi::OsString::from("/definitely/not/here"))).map(|_| ()),
        "no `just` binary found",
    );
    check.refused(
        "a JUST_BIN that is not executable is refused, never falling back to PATH",
        resolve_just_in(
            Some(std::ffi::OsString::from("/definitely/not/just")),
            Some(std::ffi::OsString::from("/usr/bin:/bin")),
        )
        .map(|_| ()),
        "JUST_BIN=/definitely/not/just is not an executable file",
    );
    let current = std::env::current_exe().expect("current executable");
    check.eq(
        "an executable JUST_BIN wins over PATH",
        resolve_just_in(
            Some(current.clone().into_os_string()),
            Some(std::ffi::OsString::from("/definitely/not/here")),
        ),
        Ok(current),
    );
    // `extern` is a qualifier between the attribute and the `fn`, and it is
    // legal and common here (`pub extern "C" fn tairitsu_component_bootstrap`).
    // A version that treated it as an ordinary token reported every
    // `#[cfg] pub extern "C" fn` as UNGATED - a fail-open on a shape this
    // repository's own docs show.
    let extern_gated = "#[cfg(target_family = \"wasm\")]\npub extern \"C\" fn run_app() -> R { }\n";
    let found = fn_definitions(extern_gated, "run_app").expect("definitions");
    check.yes(
        "a cfg above `pub extern C fn` is still attached",
        attributes_of_item(extern_gated, found[0].signature_start)
            .iter()
            .any(|span| is_cfg_attribute(span.text(extern_gated))),
    );
    // The same three spellings rustc accepts, none of which a literal prefix
    // test recognises.
    for (attribute, label) in [
        (
            "#[cfg (target_family = \"wasm\")]",
            "a cfg with a space before its paren",
        ),
        (
            "# [cfg(target_family = \"wasm\")]",
            "a cfg with trivia between # and [",
        ),
        (
            "#[cfg_attr (feature = \"x\", allow(dead_code))]",
            "a cfg_attr with a space",
        ),
    ] {
        let source = format!("{attribute}\npub fn run_app() -> R {{ }}\n");
        let found = fn_definitions(&source, "run_app").expect("definitions");
        check.yes(
            label,
            attributes_of_item(&source, found[0].signature_start)
                .iter()
                .any(|span| is_cfg_attribute(span.text(&source))),
        );
    }
    // the shared definition rule, called directly for both symbols.
    // The shared rule, called with run_app's arguments: this is the pair that
    // keeps the ENTRY POINT's cfg refusal pinned. Deleting the call site in
    // gate.rs is caught by check_refuses_each_corpus_rule_when_broken case 9
    // (the ONLY run_app definition is cfg-gated);
    // this catches the rule itself being widened.
    check.eq(
        "the shared rule accepts one unconditional run_app",
        single_definition_problems("entry", "run_app", 1, &[]),
        Vec::<String>::new(),
    );
    check.eq(
        "the shared rule refuses a cfg-gated run_app",
        single_definition_problems(
            "entry",
            "run_app",
            1,
            &["line 2: #[cfg(target_family = \"wasm\")]".to_string()],
        )
        .len(),
        1,
    );
    check.eq(
        "one unconditional definition is accepted by the shared rule",
        single_definition_problems("x", "boot_app", 1, &[]),
        Vec::<String>::new(),
    );
    check.eq(
        "two definitions are refused by the shared rule",
        single_definition_problems("x", "boot_app", 2, &[]).len(),
        1,
    );
    check.eq(
        "a cfg attribute is refused by the shared rule",
        single_definition_problems("x", "boot_app", 1, &["line 3: #[cfg(x)]".to_string()]).len(),
        1,
    );

    // the fence reader.
    check.eq(
        "a rust fence is read",
        rust_code_blocks("\u{60}\u{60}\u{60}rust\nfn a() {}\n\u{60}\u{60}\u{60}\n")
            .map(|b| b.len()),
        Ok(1),
    );
    check.eq(
        "a rust fence with an info-string suffix is read",
        rust_code_blocks("~~~rust,ignore\nfn a() {}\n~~~\n").map(|b| b.len()),
        Ok(1),
    );
    check.eq(
        "a non-rust fence is not read",
        rust_code_blocks("\u{60}\u{60}\u{60}bash\nls\n\u{60}\u{60}\u{60}\n").map(|b| b.len()),
        Ok(0),
    );
    check.yes(
        "an unterminated fence is refused",
        rust_code_blocks("\u{60}\u{60}\u{60}rust\nfn a() {}\n").is_err(),
    );

    // shift / ge are gone from the grammar: a `>>`-terminated generic list now
    // closes normally (this is S1-A), and `8 >> 1` still parses only because
    // brace_group consumes the const-generic body opaquely.
    let shift_close = "pub fn boot_app<H: Host<VNode>>(h: H) { let _ = h; }";
    check.eq(
        "a >>-terminated generic list closes (no greedy shift rule)",
        fn_definitions(shift_close, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    let shift_in_const = "fn boot_app<const N: usize>() -> [u8; { 8 >> 1 }] { } ";
    check.eq(
        "a shift inside a const-generic body is opaque to the group rule",
        fn_definitions(shift_in_const, "boot_app").map(|found| found.len()),
        Ok(1),
    );
    check.eq(
        "cfg_attr is refused like cfg",
        is_cfg_attribute("#[cfg_attr(feature = \"x\", allow(dead_code))]"),
        true,
    );
    if check.asserted != EXPECTED_SELFTEST_ASSERTIONS {
        check.failures.push(format!(
            "assertion count moved: ran {}, pinned {EXPECTED_SELFTEST_ASSERTIONS} - a shape was added or removed without updating the pin",
            check.asserted
        ));
    }
    if check.failures.is_empty() {
        Ok(check.asserted)
    } else {
        Err(check.failures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::check_corpus;
    /// Build a throwaway repository tree from (path, contents) pairs and hand its
    /// root back. The caller must delete it.
    fn synthetic_tree(files: &[(&str, &str)]) -> std::path::PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("bootstrap-order-selftest-{stamp}"));
        for (path, contents) in files {
            let full = root.join(path);
            std::fs::create_dir_all(full.parent().unwrap_or(&root)).expect("mkdir");
            std::fs::write(&full, contents).expect("write");
        }
        root
    }

    /// The two documentation pages the corpus pin expects, with the given block.
    fn doc_pages(block: &str) -> Vec<(String, String)> {
        let page = format!("## x\n\n\u{60}\u{60}\u{60}rust\n{block}\n\u{60}\u{60}\u{60}\n");
        vec![
            ("docs/en/a.md".to_string(), page.clone()),
            ("docs/zh-Hans/a.md".to_string(), page),
        ]
    }

    /// A minimal tree whose example and docs agree on the documented order.
    fn healthy_tree() -> Vec<(String, String)> {
        let ordered = "runtime::use_component(render); runtime::with_component(id, render); init_runtime(root); runtime::store_initial_vnode(id, vnode);";
        let example = format!("pub fn boot_app<H, R>(h: &mut H) {{ {ordered} }}\n");
        let entry = "pub fn run_app() -> Result<()> { let _ = bootstrap::boot_app(&mut host, || App.render())?; Ok(()) }\n";
        let mut files = vec![
            (crate::gate::EXAMPLE.to_string(), example),
            (crate::gate::ENTRY.to_string(), entry.to_string()),
        ];
        files.extend(doc_pages(ordered));
        files
    }

    fn tree_files(files: &[(String, String)]) -> Vec<(&str, &str)> {
        files
            .iter()
            .map(|(path, body)| (path.as_str(), body.as_str()))
            .collect()
    }

    /// The self-test is the gate's own pin: if it fails, nothing else may pass.
    #[test]
    fn the_self_test_passes_and_its_count_is_pinned() {
        let count = selftest().expect("self-test");
        assert_eq!(count, EXPECTED_SELFTEST_ASSERTIONS);
    }

    /// The gate ACCEPTS a healthy synthetic tree. Without this, every rejection
    /// test below could be satisfied by a `check()` that refuses everything.
    #[test]
    fn check_accepts_a_healthy_tree() {
        let files = healthy_tree();
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report.problems.is_empty(),
            "a healthy tree must be accepted, got {:?}",
            report.problems
        );
    }

    /// Every corpus-level rejection, exercised through `check()` on a synthetic
    /// tree. The hand-written lexer's self-test only pinned the LEXICAL layer, so
    /// nine of the gate's rules could be widened to constant-false without a
    /// single red - these are that pin.
    #[test]
    fn check_refuses_each_corpus_rule_when_broken() {
        // 1. a cfg-gated boot_app (and one with a same-line twin).
        let mut files = healthy_tree();
        files[0].1 = files[0].1.replace(
            "pub fn boot_app",
            "#[cfg(not(target_family = \"wasm\"))]\npub fn boot_app",
        );
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("is a second lane this gate cannot read")),
            "a cfg-gated boot_app must be refused, got {:?}",
            report.problems
        );

        // 2. the example's order loses a step.
        let mut files = healthy_tree();
        files[0].1 = files[0]
            .1
            .replace("runtime::with_component(id, render); ", "");
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report.problems.iter().any(|p| p.contains("missing step")),
            "a missing step must be refused, got {:?}",
            report.problems
        );

        // 3. a docs page teaches a different order.
        let mut files = healthy_tree();
        files[3].1 = files[3].1.replace(
            "runtime::with_component(id, render); init_runtime(root);",
            "init_runtime(root); runtime::with_component(id, render);",
        );
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("the docs teach an order")),
            "a disagreeing docs page must be refused, got {:?}",
            report.problems
        );

        // 4. a docs page loses its block entirely (the corpus shrinks).
        let mut files = healthy_tree();
        files[3].1 = "## x\n\nno code block here\n".to_string();
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report.problems.iter().any(|p| p.contains("docs corpus")),
            "a corpus below the pinned count must be refused, got {:?}",
            report.problems
        );

        // 5. run_app does not call boot_app (a look-alike helper instead).
        let mut files = healthy_tree();
        files[1].1 = files[1]
            .1
            .replace("boot_app(&mut host", "reboot_app(&mut host");
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("never calls boot_app")),
            "a look-alike entry point must be refused, got {:?}",
            report.problems
        );

        // 6. run_app re-inlines a step.
        let mut files = healthy_tree();
        files[1].1 = "pub fn run_app() -> Result<()> { let _ = init_runtime(1); let _ = boot_app(&mut host, || App.render())?; Ok(()) }\n".to_string();
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("names init_runtime")),
            "a re-inlined step must be refused, got {:?}",
            report.problems
        );

        // 7. two renders in run_app.
        let mut files = healthy_tree();
        files[1].1 = "pub fn run_app() -> Result<()> { let _a = App.render(); let _ = boot_app(&mut host, || App.render())?; Ok(()) }\n".to_string();
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("App.render() 2 time(s)")),
            "a second render must be refused, got {:?}",
            report.problems
        );

        // 9. the ONLY run_app definition is cfg-gated: the entry point's own
        // cfg refusal, with no second definition to make the count catch it.
        let mut files = healthy_tree();
        files[1].1 = format!("#[cfg(target_family = \"wasm\")]\n{}", files[1].1);
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("run_app") && p.contains("#[cfg(")),
            "a cfg-gated run_app must be refused on its own, got {:?}",
            report.problems
        );

        // 10. the example repeats a step: the example-side duplicate refusal.
        let mut files = healthy_tree();
        files[0].1 = files[0].1.replace(
            "runtime::use_component(render);",
            "runtime::use_component(render); runtime::use_component(render);",
        );
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("appear more than once")),
            "a duplicated step in the example must be refused, got {:?}",
            report.problems
        );

        // 11. a documentation page repeats a step: the docs-side refusal.
        let mut files = healthy_tree();
        files[3].1 = files[3].1.replace(
            "runtime::use_component(render);",
            "runtime::use_component(render); runtime::use_component(render);",
        );
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("appear more than once across this page")),
            "a duplicated step in a docs page must be refused, got {:?}",
            report.problems
        );

        // 13. a docs page carries an unreadable rust fence next to a good one.
        // The fence is a 9-hash raw string, which the lexer refuses outright.
        let mut files = healthy_tree();
        let over = format!("r{} \"a\"{}", "#".repeat(9), "#".repeat(9));
        files[3].1.push_str(&format!(
            "\n\u{60}\u{60}\u{60}rust\nlet bad = {over};\n\u{60}\u{60}\u{60}\n"
        ));
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("cannot read a rust block")),
            "an unreadable docs fence must be refused, got {:?}",
            report.problems
        );
        // ONE accurate refusal, not a cascade: re-reading the page in the join
        // reported a second problem, and dropping it from the corpus reported a
        // third ("a page that lost its block") although the page lost nothing.
        assert_eq!(
            report.problems.len(),
            1,
            "an unreadable docs fence must report exactly one problem, got {:?}",
            report.problems
        );
        // And the page is recorded as unreadable rather than dropped: dropping
        // it would let the corpus-size rule fire a second, wrong refusal, and
        // silently comparing only its readable block would drop the page.
        assert!(
            report
                .sequences
                .values()
                .any(|sequence| sequence == crate::gate::UNREADABLE_PAGE),
            "the unreadable page must be recorded, got {:?}",
            report.sequences
        );
        // 14. a second cfg-gated run_app.
        let mut files = healthy_tree();
        files[1].1.push_str(
            "\n#[cfg(target_family = \"wasm\")]\npub fn run_app() -> Result<()> { Ok(()) }\n",
        );
        let root = synthetic_tree(&tree_files(&files));
        let report = check_corpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("2 definition(s) of run_app")),
            "a cfg twin of run_app must be refused, got {:?}",
            report.problems
        );
    }
    /// The repository's Rust half (example, entry point, docs) passes without
    /// requiring a just binary; the full `check()` including the wiring is what
    /// the real-just integration test drives through the binary.
    #[test]
    fn the_repo_rust_half_passes() {
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let report = check_corpus(root);
        assert!(
            report.problems.is_empty(),
            "the repo tree must pass the Rust half of the gate, got {:?}",
            report.problems
        );
    }

    fn fixture_dump() -> serde_json::Value {
        serde_json::from_str(include_str!("../tests/fixtures/justfile.dump.json"))
            .expect("the justfile dump fixture is valid JSON")
    }

    type DumpMutation = Box<dyn Fn(&mut serde_json::Value)>;

    fn refusal_of(dump: &serde_json::Value) -> Result<(), String> {
        match parse_dump(&dump.to_string()) {
            Err(error) => Err(error),
            Ok(graph) => {
                let problems = wiring_problems_from_graph(&graph);
                if problems.is_empty() {
                    Ok(())
                } else {
                    Err(problems.join("\n"))
                }
            }
        }
    }

    /// Table-driven mutations of the committed just dump fixture. Each row
    /// carries the `MUT:` id used by the PR's mutation table and the refusal
    /// substring the parser/checker must produce.
    ///
    /// MUT:wiring-fixture-table — mutating the fixture JSON must red at
    /// `refusal_of`; the healthy fixture is the positive control.
    #[test]
    fn just_dump_wiring_mutations_are_refused() {
        let baseline = fixture_dump();
        assert_eq!(
            refusal_of(&baseline),
            Ok(()),
            "the unmutated fixture must be accepted"
        );
        let cases: Vec<(&str, &str, DumpMutation)> = vec![
            // MUT:wiring-ci-dep-removed — dropping the gate from BOTH `ci` and
            // `test` must red: the ci closure no longer reaches it (either one
            // alone still reaches it, which is the point of requiring both).
            (
                "wiring-ci-dep-removed",
                "not reachable from `ci` through the dependency closure",
                Box::new(|dump| {
                    for aggregate in ["ci", "test"] {
                        let dependencies = dump["recipes"][aggregate]["dependencies"]
                            .as_array_mut()
                            .expect("aggregate dependencies");
                        dependencies.retain(|dependency| {
                            dependency["recipe"] != "bootstrap-order-check"
                        });
                    }
                }),
            ),
            // MUT:wiring-recipe-renamed — renaming the gate recipe must red: the dump no longer names bootstrap-order-check.
            (
                "wiring-recipe-renamed",
                "no `bootstrap-order-check` recipe in the dump",
                Box::new(|dump| {
                    let recipes = dump["recipes"].as_object_mut().expect("recipes");
                    let mut recipe = recipes
                        .remove("bootstrap-order-check")
                        .expect("gate recipe");
                    recipe["name"] =
                        serde_json::Value::String("bootstrap-order-check-renamed".to_string());
                    recipes.insert("bootstrap-order-check-renamed".to_string(), recipe);
                }),
            ),
            // MUT:wiring-body-no-check — deleting `--check` from the gate body must red.
            (
                "wiring-body-no-check",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([["cargo run --quiet --package tairitsu-bootstrap-order --"]]);
                }),
            ),
            // MUT:wiring-body-check-x — `--check-x` is a different token and must not pass for `--check`.
            (
                "wiring-body-check-x",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([[
                        "cargo run --quiet --package tairitsu-bootstrap-order -- --check-x"
                    ]]);
                }),
            ),
            // MUT:wiring-recipes-missing — a dump without the top-level `recipes` field must be refused, never read as an empty graph.
            (
                "wiring-recipes-missing",
                "missing the `recipes` field",
                Box::new(|dump| {
                    let _ = dump.as_object_mut().expect("object").remove("recipes");
                }),
            ),
            // MUT:wiring-dependencies-not-array — `dependencies` as a string is a schema refusal.
            (
                "wiring-dependencies-not-array",
                "field `dependencies` is not an array",
                Box::new(|dump| {
                    dump["recipes"]["ci"]["dependencies"] =
                        serde_json::Value::String("bootstrap-order-check".to_string());
                }),
            ),
            // MUT:wiring-body-missing — a recipe without `body` is a schema refusal.
            (
                "wiring-body-missing",
                "has no `body` field",
                Box::new(|dump| {
                    let _ = dump["recipes"]["bootstrap-order-check"]
                        .as_object_mut()
                        .expect("gate recipe")
                        .remove("body");
                }),
            ),
            // MUT:wiring-body-not-array — `body` as a string is a schema refusal.
            (
                "wiring-body-not-array",
                "field `body` is not an array",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] =
                        serde_json::Value::String("cargo run".to_string());
                }),
            ),
            // MUT:wiring-dependency-not-object — a dependency entry as a string is a schema refusal.
            (
                "wiring-dependency-not-object",
                "dependency 1 is not an object",
                Box::new(|dump| {
                    dump["recipes"]["ci"]["dependencies"][0] =
                        serde_json::Value::String("bootstrap-order-check".to_string());
                }),
            ),
            // MUT:wiring-dependency-missing-recipe — a dependency object without `recipe` is a schema refusal.
            (
                "wiring-dependency-missing-recipe",
                "dependency 1 has no string `recipe` field",
                Box::new(|dump| {
                    let _ = dump["recipes"]["ci"]["dependencies"][0]
                        .as_object_mut()
                        .expect("dependency")
                        .remove("recipe");
                }),
            ),
            // MUT:wiring-target-parameters — a parameterised gate recipe cannot be run by `ci` with no arguments.
            (
                "wiring-target-parameters",
                "takes 1 parameter",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["parameters"]
                        .as_array_mut()
                        .expect("parameters")
                        .push(serde_json::json!({"name": "x"}));
                }),
            ),
            // MUT:wiring-ci-parameters — a parameterised `ci` aggregate is refused too.
            (
                "wiring-ci-parameters",
                "`ci` recipe takes 1 parameter",
                Box::new(|dump| {
                    dump["recipes"]["ci"]["parameters"]
                        .as_array_mut()
                        .expect("parameters")
                        .push(serde_json::json!({"name": "x"}));
                }),
            ),
            // MUT:wiring-body-echo-prefix — `echo cargo run ...` does not run the gate.
            (
                "wiring-body-echo-prefix",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([[
                        "echo cargo run --quiet --package tairitsu-bootstrap-order -- --check"
                    ]]);
                }),
            ),
            // MUT:wiring-body-or-true — `--check || true` turns a red gate green.
            (
                "wiring-body-or-true",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([[
                        "cargo run --quiet --package tairitsu-bootstrap-order -- --check || true"
                    ]]);
                }),
            ),
            // MUT:wiring-body-pipe — `--check | cat` hides the gate's exit status.
            (
                "wiring-body-pipe",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([[
                        "cargo run --quiet --package tairitsu-bootstrap-order -- --check | cat"
                    ]]);
                }),
            ),
            // MUT:wiring-body-list-then-check — argv order `--list --check` runs --list and exits 0.
            (
                "wiring-body-list-then-check",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([[
                        "cargo run --quiet --package tairitsu-bootstrap-order -- --list --check"
                    ]]);
                }),
            ),
            // MUT:wiring-body-extra-line — an extra body line is a second command just runs.
            (
                "wiring-body-extra-line",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([
                        ["cargo run --quiet --package tairitsu-bootstrap-order -- --check"],
                        ["true"]
                    ]);
                }),
            ),
            // MUT:wiring-body-interpolation — a `{{...}}` fragment is not literal tokens and is refused.
            (
                "wiring-body-interpolation",
                "contains a just interpolation",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"][0][0] =
                        serde_json::json!([["variable", "python"]]);
                }),
            ),
            // MUT:wiring-mapped-argument — a gate name passed as a mapped-dependency ARGUMENT is not a dependency.
            (
                "wiring-mapped-argument",
                "not reachable from `ci` through the dependency closure",
                Box::new(|dump| {
                    dump["recipes"]["test"]["dependencies"] = serde_json::json!([]);
                    dump["recipes"]["ci"]["dependencies"] = serde_json::json!([{
                        "arguments": ["bootstrap-order-check"],
                        "recipe": "wit-sync-check",
                        "star": null
                    }]);
                }),
            ),
            // MUT:wiring-unknown-dependency — a dependency that is not a recipe in the dump is refused, not skipped.
            (
                "wiring-unknown-dependency",
                "`no-such-recipe` is a dependency in the recipe graph but is not a recipe in the dump",
                Box::new(|dump| {
                    dump["recipes"]["ci"]["dependencies"]
                        .as_array_mut()
                        .expect("ci dependencies")
                        .push(serde_json::json!({
                            "arguments": [],
                            "recipe": "no-such-recipe",
                            "star": null
                        }));
                }),
            ),
            // MUT:wiring-ci-missing — no `ci` aggregate means the gate is never wired into verification.
            (
                "wiring-ci-missing",
                "no `ci` recipe",
                Box::new(|dump| {
                    let _ = dump["recipes"].as_object_mut().expect("recipes").remove("ci");
                }),
            ),
            // MUT:wiring-recipes-not-object — `recipes` as an array is a schema refusal.
            (
                "wiring-recipes-not-object",
                "`recipes` is not an object keyed by recipe name",
                Box::new(|dump| {
                    dump["recipes"] = serde_json::json!([]);
                }),
            ),
            // MUT:wiring-recipe-not-object — a recipe value that is not an object is a schema refusal.
            (
                "wiring-recipe-not-object",
                "recipe `ci` is not a JSON object",
                Box::new(|dump| {
                    dump["recipes"]["ci"] = serde_json::json!("ci");
                }),
            ),
            // MUT:wiring-name-disagrees — a recipe key that disagrees with its `name` field is refused.
            (
                "wiring-name-disagrees",
                "disagrees with its `name`",
                Box::new(|dump| {
                    dump["recipes"]["ci"]["name"] = serde_json::json!("not-ci");
                }),
            ),
            // MUT:wiring-parameters-missing — a recipe without `parameters` is a schema refusal.
            (
                "wiring-parameters-missing",
                "has no `parameters` field",
                Box::new(|dump| {
                    let _ = dump["recipes"]["bootstrap-order-check"]
                        .as_object_mut()
                        .expect("gate recipe")
                        .remove("parameters");
                }),
            ),
            // MUT:wiring-body-line-not-array — a body line that is not an array is a schema refusal.
            (
                "wiring-body-line-not-array",
                "body line 1 is not an array",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"] =
                        serde_json::json!(["not-an-array"]);
                }),
            ),
            // MUT:wiring-body-fragment-kind — a body fragment that is neither a string nor an interpolation is refused.
            (
                "wiring-body-fragment-kind",
                "fragment that is neither a string nor an interpolation",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["body"][0][0] =
                        serde_json::json!(5);
                }),
            ),
            // MUT:wiring-ci-wiring-test-dep-removed — dropping the real-just test
            // recipe from both aggregates must red too: ci must reach both.
            (
                "wiring-ci-wiring-test-dep-removed",
                "`bootstrap-order-wiring-test` is not reachable from `ci` through the dependency closure",
                Box::new(|dump| {
                    for aggregate in ["ci", "test"] {
                        let dependencies = dump["recipes"][aggregate]["dependencies"]
                            .as_array_mut()
                            .expect("aggregate dependencies");
                        dependencies.retain(|dependency| {
                            dependency["recipe"] != "bootstrap-order-wiring-test"
                        });
                    }
                }),
            ),
            // MUT:wiring-test-body-changed — the real-just test recipe body must keep its exact tokens; dropping --ignored must red.
            (
                "wiring-test-body-changed",
                "recipe body must be exactly one line whose tokens are",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-wiring-test"]["body"] = serde_json::json!([[
                        "cargo test --package tairitsu-bootstrap-order --test just_dump"
                    ]]);
                }),
            ),
            // MUT:wiring-name-missing — a recipe without `name` is a schema refusal, not a default.
            (
                "wiring-name-missing",
                "has no string `name` field",
                Box::new(|dump| {
                    let _ = dump["recipes"]["bootstrap-order-check"]
                        .as_object_mut()
                        .expect("gate recipe")
                        .remove("name");
                }),
            ),
            // MUT:wiring-quiet-missing — a recipe without `quiet` is a schema refusal, not a default false.
            (
                "wiring-quiet-missing",
                "has no boolean `quiet` field",
                Box::new(|dump| {
                    let _ = dump["recipes"]["bootstrap-order-check"]
                        .as_object_mut()
                        .expect("gate recipe")
                        .remove("quiet");
                }),
            ),
            // MUT:wiring-quiet-not-bool — a non-boolean `quiet` is a schema refusal too.
            (
                "wiring-quiet-not-bool",
                "has no boolean `quiet` field",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["quiet"] =
                        serde_json::json!("yes");
                }),
            ),
            // MUT:wiring-attributes-missing — a recipe without `attributes` is a
            // schema refusal, not an empty list.
            (
                "wiring-attributes-missing",
                "has no `attributes` field",
                Box::new(|dump| {
                    let _ = dump["recipes"]["bootstrap-order-check"]
                        .as_object_mut()
                        .expect("gate recipe")
                        .remove("attributes");
                }),
            ),
            // MUT:wiring-shebang-missing — a recipe without `shebang` is a
            // schema refusal too.
            (
                "wiring-shebang-missing",
                "has no boolean `shebang` field",
                Box::new(|dump| {
                    let _ = dump["recipes"]["bootstrap-order-check"]
                        .as_object_mut()
                        .expect("gate recipe")
                        .remove("shebang");
                }),
            ),
            // MUT:wiring-attrib-script — `[script('/bin/true')]` replaces the body
            // with an interpreter call: the gate would not run at all.
            (
                "wiring-attrib-script",
                "carries 1 attribute(s)",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["attributes"] = serde_json::json!([{
                        "script": {"command": "/bin/true", "arguments": []}
                    }]);
                }),
            ),
            // MUT:wiring-attrib-confirm — `[confirm(..)]` refuses to run without
            // an interactive answer, so a non-interactive run exits non-zero.
            (
                "wiring-attrib-confirm",
                "carries 1 attribute(s)",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["attributes"] =
                        serde_json::json!([{"confirm": "sure?"}]);
                }),
            ),
            // MUT:wiring-attrib-os — an os gate plus a second attribute: just
            // decides at parse time whether the recipe even exists.
            (
                "wiring-attrib-os",
                "carries 2 attribute(s)",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["attributes"] =
                        serde_json::json!(["windows", {"no-exit-message": true}]);
                }),
            ),
            // MUT:wiring-shebang — a `#!` body is run by that interpreter, so the
            // body text is not the command.
            (
                "wiring-shebang",
                "body starts with `#!`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["shebang"] =
                        serde_json::Value::Bool(true);
                }),
            ),
            // MUT:wiring-settings-shell — `set shell := ["true", "-c"]` keeps the
            // body text and runs a different program.
            (
                "wiring-settings-shell",
                "must run under a POSIX `sh` or `bash`",
                Box::new(|dump| {
                    dump["settings"]["shell"] =
                        serde_json::json!({"command": "true", "arguments": ["-c"]});
                }),
            ),
            // MUT:wiring-settings-shell-flags — a POSIX shell with an extra flag
            // (`-cu`) still changes how the body is interpreted.
            (
                "wiring-settings-shell-flags",
                "must run as `bash -c <line>`",
                Box::new(|dump| {
                    dump["settings"]["shell"] =
                        serde_json::json!({"command": "bash", "arguments": ["-cu"]});
                }),
            ),
            // MUT:wiring-settings-missing — a dump without `settings` is a schema
            // refusal rather than an assumed default shell.
            (
                "wiring-settings-missing",
                "has no `settings` field",
                Box::new(|dump| {
                    let _ = dump.as_object_mut().expect("object").remove("settings");
                }),
            ),
            // MUT:wiring-settings-default-script — `set default-script` makes
            // `Recipe::is_script` true for every recipe, so the gate runs through
            // script-interpreter instead of the shell while its body is unchanged.
            (
                "wiring-settings-default-script",
                "a gate recipe must run as a shell command, not a script file",
                Box::new(|dump| {
                    dump["settings"]["default_script"] = serde_json::Value::Bool(true);
                }),
            ),
            // MUT:wiring-settings-script-interpreter — a non-null
            // `script-interpreter` is refused (just 1.59 skips the field in its
            // dump, so this is the forward-compatible shape).
            (
                "wiring-settings-script-interpreter",
                "`settings.script_interpreter` is set",
                Box::new(|dump| {
                    dump["settings"]["script_interpreter"] =
                        serde_json::json!(["/bin/true"]);
                }),
            ),
            // MUT:wiring-gate-recipe-deps — a gate recipe with a dependency runs
            // that dependency first; the body can be intact and still not be the
            // only thing executed.
            (
                "wiring-gate-recipe-deps",
                "a gate recipe must have no dependencies",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-check"]["dependencies"] =
                        serde_json::json!([{
                            "arguments": [],
                            "recipe": "wit-sync-check",
                            "star": null
                        }]);
                }),
            ),
            // MUT:wiring-test-closure-dep-removed — `ci` alone is not enough:
            // .github/workflows/test.yml runs `just test`, so dropping the gate
            // from `test` must red while `ci` still carries it.
            (
                "wiring-test-closure-dep-removed",
                "not reachable from `test` through the dependency closure",
                Box::new(|dump| {
                    let dependencies = dump["recipes"]["test"]["dependencies"]
                        .as_array_mut()
                        .expect("test dependencies");
                    dependencies
                        .retain(|dependency| dependency["recipe"] != "bootstrap-order-check");
                }),
            ),
            // MUT:wiring-test-closure-wiring-test-dep-removed — the CI closure
            // rule applies to the real-just test recipe too.
            (
                "wiring-test-closure-wiring-test-dep-removed",
                "`bootstrap-order-wiring-test` is not reachable from `test` through the dependency closure",
                Box::new(|dump| {
                    let dependencies = dump["recipes"]["test"]["dependencies"]
                        .as_array_mut()
                        .expect("test dependencies");
                    dependencies.retain(|dependency| {
                        dependency["recipe"] != "bootstrap-order-wiring-test"
                    });
                }),
            ),
            // MUT:wiring-test-missing — without a `test` recipe the workflow at
            // .github/workflows/test.yml has nothing to run.
            (
                "wiring-test-missing",
                "no `test` recipe",
                Box::new(|dump| {
                    let _ = dump["recipes"]
                        .as_object_mut()
                        .expect("recipes")
                        .remove("test");
                }),
            ),
            // MUT:wiring-ci-example-test-dep-removed — dropping the example
            // test recipe from BOTH aggregates must red: the ci closure no
            // longer reaches it (the `test` edge alone still reaches it, which
            // is the point of requiring both).
            (
                "wiring-ci-example-test-dep-removed",
                "`bootstrap-order-example-test` is not reachable from `ci` through the dependency closure",
                Box::new(|dump| {
                    for aggregate in ["ci", "test"] {
                        let dependencies = dump["recipes"][aggregate]["dependencies"]
                            .as_array_mut()
                            .expect("aggregate dependencies");
                        dependencies.retain(|dependency| {
                            dependency["recipe"] != "bootstrap-order-example-test"
                        });
                    }
                }),
            ),
            // MUT:wiring-test-closure-example-test-dep-removed — the test
            // closure rule applies to the example test recipe too: dropped
            // from `test` while `ci` still names it directly must red.
            (
                "wiring-test-closure-example-test-dep-removed",
                "`bootstrap-order-example-test` is not reachable from `test` through the dependency closure",
                Box::new(|dump| {
                    let dependencies = dump["recipes"]["test"]["dependencies"]
                        .as_array_mut()
                        .expect("test dependencies");
                    dependencies.retain(|dependency| {
                        dependency["recipe"] != "bootstrap-order-example-test"
                    });
                }),
            ),
            // MUT:wiring-example-test-recipe-missing — a dump without the
            // example test recipe is a refusal, never an empty shape.
            (
                "wiring-example-test-recipe-missing",
                "no `bootstrap-order-example-test` recipe in the dump",
                Box::new(|dump| {
                    let _ = dump["recipes"]
                        .as_object_mut()
                        .expect("recipes")
                        .remove("bootstrap-order-example-test");
                }),
            ),
            // MUT:wiring-example-test-parameters — a parameterised example test
            // recipe cannot be run bare by `test` or `ci`.
            (
                "wiring-example-test-parameters",
                "`bootstrap-order-example-test` recipe takes 1 parameter",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["parameters"]
                        .as_array_mut()
                        .expect("parameters")
                        .push(serde_json::json!({"name": "x"}));
                }),
            ),
            // MUT:wiring-example-test-recipe-deps — a dependency on the example
            // test recipe runs first; the pin can be intact and still not be
            // the only thing executed.
            (
                "wiring-example-test-recipe-deps",
                "`bootstrap-order-example-test` recipe has 1 dependency(ies)",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["dependencies"] =
                        serde_json::json!([{"arguments": [], "recipe": "wit-sync-check", "star": null}]);
                }),
            ),
            // MUT:wiring-example-test-attrib-os — an os gate decides at parse
            // time whether the example test recipe exists on this platform.
            (
                "wiring-example-test-attrib-os",
                "`bootstrap-order-example-test` recipe carries 1 attribute(s)",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["attributes"] =
                        serde_json::json!(["windows"]);
                }),
            ),
            // MUT:wiring-example-test-body-echo-ok — replacing the guarded body
            // with `echo ok` stops running the pin; the body rule must refuse it.
            (
                "wiring-example-test-body-echo-ok",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] =
                        serde_json::json!([["echo ok"]]);
                }),
            ),
            // MUT:wiring-example-test-body-echo-quoted — echoing the command text
            // is not running it: the quoted token never matches the command's
            // tokens, so the body rule refuses it too.
            (
                "wiring-example-test-body-echo-quoted",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "echo \"cargo test --package tairitsu-website --test bootstrap_order\""
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-or-true — chaining the command with
            // `|| true` swallows its exit code even though the tokens are all
            // there; the statement boundary after the command is what refuses it.
            (
                "wiring-example-test-body-or-true",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "if true; then cargo test --package tairitsu-website --test bootstrap_order || true; fi"
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-interpolation — a `{{...}}` fragment in
            // the example-test body is refused like any other wiring recipe's.
            (
                "wiring-example-test-body-interpolation",
                "contains a just interpolation",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"][0][0] =
                        serde_json::json!([["variable", "python"]]);
                }),
            ),
            // MUT:wiring-example-test-body-comment-keyword-then — a `# then <cmd>;
            // fi` body is only a comment: the `#` starts a word comment, the
            // command is not at a command position, and the body must be refused
            // (counting the literal word `then` behind a `#` accepted it once).
            (
                "wiring-example-test-body-comment-keyword-then",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "# then cargo test --package tairitsu-website --test bootstrap_order; fi"
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-echo-then-comment — `echo ok # then <cmd>;
            // fi` runs only `echo ok`; the commented keyword must not make the
            // command look like it stands at a command position.
            (
                "wiring-example-test-body-echo-then-comment",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "echo ok # then cargo test --package tairitsu-website --test bootstrap_order; fi"
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-comment-then — the comment form without
            // the trailing `fi` must be refused as well.
            (
                "wiring-example-test-body-comment-then",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "# then cargo test --package tairitsu-website --test bootstrap_order"
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-keyword-argument — `echo then <cmd>` puts
            // `then` at an ARGUMENT position; it is not a keyword there, so the
            // command is not at a command position and the body must be refused.
            (
                "wiring-example-test-body-keyword-argument",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "echo then cargo test --package tairitsu-website --test bootstrap_order"
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-trailing-true — `<cmd>; true` runs the
            // test and then overwrites its status; the successor after the
            // separators is `true`, not `else` / `fi`, so the body is refused.
            (
                "wiring-example-test-body-trailing-true",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "if true; then cargo test --package tairitsu-website --test bootstrap_order; true; fi"
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-contingent-or — `true || <cmd>; fi`
            // never runs the command; a `||` before it makes the position
            // contingent, so the body is refused even though the command stands
            // after a keyword-free operator.
            (
                "wiring-example-test-body-contingent-or",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([["if true || cargo test --package tairitsu-website --test bootstrap_order; then echo x; fi"]]);
                }),
            ),
            // MUT:wiring-example-test-body-contingent-and — `false && <cmd>` never
            // runs it either: the same contingent position behind `&&`.
            (
                "wiring-example-test-body-contingent-and",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "false && cargo test --package tairitsu-website --test bootstrap_order; fi"
                    ]]);
                }),
            ),
            // MUT:wiring-example-test-body-piped-into — `<cmd> | cat` was refused as
            // a successor; `echo x | <cmd>` must be refused as a predecessor too
            // (the status is the pipeline's, not the command's).
            (
                "wiring-example-test-body-piped-into",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([["echo x | cargo test --package tairitsu-website --test bootstrap_order; fi"]]);
                }),
            ),
            // MUT:wiring-example-test-body-negated — `! <cmd>; fi` inverts the
            // status; `!` is not a keyword that keeps a command position, so the
            // command after it is not at an eligible position.
            (
                "wiring-example-test-body-negated",
                "the `bootstrap-order-example-test` recipe body must still run `cargo test --package tairitsu-website --test bootstrap_order`",
                Box::new(|dump| {
                    dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
                        "! cargo test --package tairitsu-website --test bootstrap_order; fi"
                    ]]);
                }),
            ),
        ];
        for (id, expected, mutate) in cases {
            let mut dump = baseline.clone();
            mutate(&mut dump);
            let outcome = refusal_of(&dump);
            assert!(outcome.is_err(), "MUT:{id} must be refused, got Ok");
            let message = outcome.expect_err("refused");
            assert!(
                message.contains(expected),
                "MUT:{id}: refusal was {message:?}, expected it to contain {expected:?}"
            );
        }
        // MUT:wiring-dump-not-json — a non-JSON stdout is a refusal, not a skip.
        let message = parse_dump("{not json").expect_err("invalid JSON must be refused");
        assert!(message.contains("not valid JSON"), "got {message:?}");
    }

    /// Positive mutations of the fixture: the closure expands transitively,
    /// just's quiet `@` marker is accepted on a body line, and --print-wiring
    /// renders the quiet recipe with its `@` head.
    ///
    /// MUT:wiring-transitive-dep — ci -> ci-route -> all three wiring recipes
    /// must be accepted (a direct-dependency-only closure would refuse it).
    /// MUT:wiring-at-prefix-body — a body line whose quiet marker is `@` is
    /// still the same shell tokens.
    /// MUT:wiring-at-prefix-print — a quiet recipe renders with `@` in
    /// --print-wiring.
    #[test]
    fn just_dump_wiring_positive_shapes_are_accepted() {
        let mut dump = fixture_dump();
        dump["recipes"]["ci-route"] = serde_json::json!({
            "attributes": [],
            "body": [["echo route"]],
            "dependencies": [
                {"arguments": [], "recipe": "bootstrap-order-check", "star": null},
                {"arguments": [], "recipe": "bootstrap-order-wiring-test", "star": null},
                {"arguments": [], "recipe": "bootstrap-order-example-test", "star": null}
            ],
            "doc": null,
            "name": "ci-route",
            "parameters": [],
            "priors": 2,
            "private": false,
            "quiet": false,
            "namepath": "ci-route",
            "shebang": false
        });
        dump["recipes"]["ci"]["dependencies"] = serde_json::json!([{
            "arguments": [],
            "recipe": "ci-route",
            "star": null
        }]);
        assert_eq!(
            refusal_of(&dump),
            Ok(()),
            "MUT:wiring-transitive-dep: ci -> ci-route -> all three wiring recipes must be accepted"
        );

        // MUT:wiring-at-prefix-body — the quiet marker is not a shell token.
        let mut dump = fixture_dump();
        dump["recipes"]["bootstrap-order-check"]["body"] = serde_json::json!([[
            "@cargo run --quiet --package tairitsu-bootstrap-order -- --check"
        ]]);
        assert_eq!(
            refusal_of(&dump),
            Ok(()),
            "MUT:wiring-at-prefix-body: a leading @ on the body line must be accepted"
        );

        // MUT:wiring-at-prefix-print — the quiet head is rendered back with @.
        let mut dump = fixture_dump();
        dump["recipes"]["bootstrap-order-check"]["quiet"] = serde_json::Value::Bool(true);
        let graph = parse_dump(&dump.to_string()).expect("quiet fixture parses");
        assert_eq!(
            wiring_problems_from_graph(&graph),
            Vec::<String>::new(),
            "a quiet recipe must still satisfy the wiring rule"
        );
        let printed = print_wiring_from_graph(&graph).expect("quiet recipe renders");
        assert!(
            printed.starts_with(&format!("@{WIRING_RECIPE}:\n    {WIRING_COMMAND}\n")),
            "MUT:wiring-at-prefix-print: got {printed:?}"
        );

        // MUT:wiring-example-test-body-comment-after — a trailing `# comment`
        // between the command and `fi` is skipped, not read as a word: with the
        // `#` branch removed this healthy shape is refused.
        let mut dump = fixture_dump();
        dump["recipes"]["bootstrap-order-example-test"]["body"] = serde_json::json!([[
            "if true; then cargo test --package tairitsu-website --test bootstrap_order # ok",
            "fi"
        ]]);
        assert_eq!(
            refusal_of(&dump),
            Ok(()),
            "MUT:wiring-example-test-body-comment-after: a trailing comment must not refuse the body"
        );

        // MUT:wiring-settings-indentation-absent — a just 1.53.0 dump predates
        // `settings.indentation` (1.56.0), so its absence must parse and fall
        // back to a four-space render.
        let mut dump = fixture_dump();
        let _ = dump["settings"]
            .as_object_mut()
            .expect("settings")
            .remove("indentation");
        let graph = parse_dump(&dump.to_string()).expect("1.53-shaped dump parses");
        assert_eq!(
            wiring_problems_from_graph(&graph),
            Vec::<String>::new(),
            "MUT:wiring-settings-indentation-absent: a dump without indentation is healthy"
        );
        assert_eq!(
            print_wiring_from_graph(&graph).expect("renders"),
            format!("{WIRING_RECIPE}:\n    {WIRING_COMMAND}\n"),
            "MUT:wiring-settings-indentation-absent: four spaces when indentation is absent"
        );
    }

    /// MUT:wiring-print-indent — --print-wiring must render the justfile's own
    /// body indent. A tab-indented recipe (legal when `settings.indentation` is
    /// unset) printed as four spaces would red the byte reconciliation against
    /// a perfectly healthy justfile.
    #[test]
    fn print_wiring_follows_the_requested_indent() {
        let graph = parse_dump(include_str!("../tests/fixtures/justfile.dump.json"))
            .expect("fixture parses");
        let tabbed = crate::wiring::print_wiring_with_indent(&graph, Some("\t")).expect("renders");
        assert_eq!(
            tabbed,
            format!("{WIRING_RECIPE}:\n\t{WIRING_COMMAND}\n"),
            "MUT:wiring-print-indent: a tab indent must be rendered as a tab"
        );
        let pinned = print_wiring_from_graph(&graph).expect("renders");
        assert_eq!(
            pinned,
            format!("{WIRING_RECIPE}:\n    {WIRING_COMMAND}\n"),
            "MUT:wiring-print-indent: the default render is four spaces"
        );
        // MUT:wiring-print-indent-settings — the graph's own
        // `settings.indentation` must be honoured by print_wiring_from_graph
        // (the `or_else(graph.indentation)` arm), not only an explicit indent.
        let mut dump: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/justfile.dump.json"))
                .expect("fixture JSON");
        dump["settings"]["indentation"] = serde_json::json!("\t");
        let tab_graph = parse_dump(&dump.to_string()).expect("tab indentation parses");
        assert_eq!(
            print_wiring_from_graph(&tab_graph).expect("renders"),
            format!("{WIRING_RECIPE}:\n\t{WIRING_COMMAND}\n"),
            "MUT:wiring-print-indent-settings: settings.indentation must drive the render"
        );
    }

    #[test]
    fn the_library_crate_tokenizes_its_own_grammar() {
        let tokens = tokenize("fn a() {}").expect("tokens");
        assert!(tokens.iter().any(|token| token.is_ident("fn a() {}", "fn")));
    }

    /// MUT:wiring-stderr-relayed — a just that exits non-zero must be refused
    /// and its stderr relayed verbatim; a fake just proves the refusal path
    /// does not need the real binary.
    #[cfg(unix)]
    #[test]
    fn a_failing_just_relays_its_stderr_and_refuses() {
        use std::os::unix::fs::PermissionsExt;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("bootstrap-order-fake-just-{stamp}"));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let script = dir.join("just");
        std::fs::write(
            &script,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"just 1.59.0\"; exit 0; fi\necho \"error: boom\" >&2\nexit 7\n",
        )
        .expect("write script");
        let mut permissions = std::fs::metadata(&script).expect("metadata").permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(&script, permissions).expect("chmod");
        let outcome = crate::wiring::load_recipe_graph_from(&script, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        let error = outcome.expect_err("a failing just must be refused");
        assert!(
            error.contains("error: boom"),
            "stderr must be relayed verbatim, got {error:?}"
        );
        assert!(
            error.contains("exit status"),
            "the refusal must name the exit status, got {error:?}"
        );
    }

    const REPO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

    #[cfg(unix)]
    static JUST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[cfg(unix)]
    fn temp_dir(label: &str) -> std::path::PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("bootstrap-order-{label}-{stamp}"));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[cfg(unix)]
    fn write_executable(dir: &std::path::Path, name: &str, contents: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, contents).expect("write fake just");
        let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(&path, permissions).expect("chmod");
        path
    }

    #[cfg(unix)]
    fn fake_just_with_dump(dir: &std::path::Path, version: &str, dump: &str) -> std::path::PathBuf {
        let dump_path = dir.join("dump.json");
        std::fs::write(&dump_path, dump).expect("write dump");
        write_executable(
            dir,
            "just",
            &format!(
                "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"{version}\"; exit 0; fi\ncat \"{}\"\n",
                dump_path.display()
            ),
        )
    }

    #[cfg(unix)]
    struct EnvRestore {
        just_bin: Option<std::ffi::OsString>,
        path: Option<std::ffi::OsString>,
    }

    #[cfg(unix)]
    impl Drop for EnvRestore {
        fn drop(&mut self) {
            match &self.just_bin {
                Some(value) => std::env::set_var("JUST_BIN", value),
                None => std::env::remove_var("JUST_BIN"),
            }
            match &self.path {
                Some(value) => std::env::set_var("PATH", value),
                None => std::env::remove_var("PATH"),
            }
        }
    }

    #[cfg(unix)]
    fn with_just_env<T>(
        just_bin: Option<&std::path::Path>,
        path: Option<&std::path::Path>,
        body: impl FnOnce() -> T,
    ) -> T {
        let _lock = JUST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _restore = EnvRestore {
            just_bin: std::env::var_os("JUST_BIN"),
            path: std::env::var_os("PATH"),
        };
        match just_bin {
            Some(value) => std::env::set_var("JUST_BIN", value),
            None => std::env::remove_var("JUST_BIN"),
        }
        if let Some(value) = path {
            std::env::set_var("PATH", value);
        }
        body()
    }

    /// MUT:wiring-check-entry-version-floor — a fake just answering
    /// `just 1.52.9` must make `check(root)` report the version refusal
    /// through the real entry point, not just the pure version helper.
    #[cfg(unix)]
    #[test]
    fn check_refuses_an_old_just_through_the_entry_point() {
        let dir = temp_dir("old-just");
        let script = fake_just_with_dump(
            &dir,
            "just 1.52.9",
            include_str!("../tests/fixtures/justfile.dump.json"),
        );
        let report = with_just_env(Some(&script), None, || {
            crate::gate::check(std::path::Path::new(REPO_ROOT))
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.contains("older than the minimum 1.53.0")),
            "MUT:wiring-check-entry-version-floor: got {:?}",
            report.problems
        );
    }

    /// MUT:wiring-check-entry-dump-failure — a fake just that exits non-zero
    /// on `--dump` must make `check(root)` report the refusal and relay
    /// its stderr through the real entry point.
    #[cfg(unix)]
    #[test]
    fn check_refuses_a_failing_just_through_the_entry_point() {
        let dir = temp_dir("failing-just");
        let script = write_executable(
            &dir,
            "just",
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"just 1.59.0\"; exit 0; fi\necho \"error: boom\" >&2\nexit 7\n",
        );
        let report = with_just_env(Some(&script), None, || {
            crate::gate::check(std::path::Path::new(REPO_ROOT))
        });
        let _ = std::fs::remove_dir_all(&dir);
        let joined = report.problems.join("\n");
        assert!(
            joined.contains("error: boom"),
            "MUT:wiring-check-entry-dump-failure: stderr must be relayed, got {joined:?}"
        );
        assert!(
            joined.contains("exit status"),
            "MUT:wiring-check-entry-dump-failure: the exit status must be named, got {joined:?}"
        );
    }

    /// MUT:wiring-check-entry-ci-closure — a fake just returning valid JSON
    /// with `bootstrap-order-check` removed from `ci` must make
    /// `check(root)` report the closure refusal through the real entry point.
    #[cfg(unix)]
    #[test]
    fn check_refuses_ci_missing_gate_through_the_entry_point() {
        let dir = temp_dir("ci-missing-gate");
        let mut dump: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/justfile.dump.json"))
                .expect("fixture is JSON");
        for aggregate in ["ci", "test"] {
            let dependencies = dump["recipes"][aggregate]["dependencies"]
                .as_array_mut()
                .expect("aggregate dependencies");
            dependencies.retain(|dependency| dependency["recipe"] != "bootstrap-order-check");
        }
        let script = fake_just_with_dump(&dir, "just 1.59.0", &dump.to_string());
        let report = with_just_env(Some(&script), None, || {
            crate::gate::check(std::path::Path::new(REPO_ROOT))
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            report.problems.iter().any(|problem| problem
                .contains("not reachable from `ci` through the dependency closure")),
            "MUT:wiring-check-entry-ci-closure: got {:?}",
            report.problems
        );
    }

    /// MUT:wiring-check-entry-test-closure-example — a fake just returning
    /// valid JSON with `bootstrap-order-example-test` removed from `test`
    /// must make `check(root)` report the closure refusal through the real
    /// entry point: `just bootstrap-order-check` is what reddens on that cut.
    #[cfg(unix)]
    #[test]
    fn check_refuses_test_missing_example_test_through_the_entry_point() {
        let dir = temp_dir("test-missing-example-test");
        let mut dump: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/justfile.dump.json"))
                .expect("fixture is JSON");
        let dependencies = dump["recipes"]["test"]["dependencies"]
            .as_array_mut()
            .expect("test dependencies");
        dependencies.retain(|dependency| dependency["recipe"] != "bootstrap-order-example-test");
        let script = fake_just_with_dump(&dir, "just 1.59.0", &dump.to_string());
        let report = with_just_env(Some(&script), None, || {
            crate::gate::check(std::path::Path::new(REPO_ROOT))
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            report.problems.iter().any(|problem| problem.contains(
                "`bootstrap-order-example-test` is not reachable from `test` through the dependency closure"
            )),
            "MUT:wiring-check-entry-test-closure-example: got {:?}",
            report.problems
        );
    }

    /// MUT:wiring-check-entry-just-missing — a non-executable JUST_BIN and a
    /// missing just on an empty PATH must both make `check(root)` report a
    /// refusal through the real entry point.
    #[cfg(unix)]
    #[test]
    fn check_refuses_missing_or_non_executable_just_through_the_entry_point() {
        let dir = temp_dir("missing-just");
        let non_executable = dir.join("just");
        std::fs::write(&non_executable, "#!/bin/sh\nexit 0\n").expect("write");
        let report = with_just_env(Some(&non_executable), None, || {
            crate::gate::check(std::path::Path::new(REPO_ROOT))
        });
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.contains("is not an executable file")),
            "MUT:wiring-check-entry-just-missing: non-executable JUST_BIN got {:?}",
            report.problems
        );
        let empty_bin = dir.join("empty-bin");
        std::fs::create_dir_all(&empty_bin).expect("mkdir");
        let report = with_just_env(None, Some(&empty_bin), || {
            crate::gate::check(std::path::Path::new(REPO_ROOT))
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.contains("no `just` binary found")),
            "MUT:wiring-check-entry-just-missing: missing just got {:?}",
            report.problems
        );
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.contains("install just >= 1.53.0")),
            "MUT:wiring-check-entry-just-missing: install hint got {:?}",
            report.problems
        );
    }

    /// MUT:wiring-check-entry-healthy — a fake just returning the healthy
    /// fixture must leave `check(root)` with no problems; the entry-point
    /// tests above must not be satisfied by a check() that refuses everything.
    #[cfg(unix)]
    #[test]
    fn check_accepts_a_healthy_fake_just_through_the_entry_point() {
        let dir = temp_dir("healthy-just");
        let script = fake_just_with_dump(
            &dir,
            "just 1.59.0",
            include_str!("../tests/fixtures/justfile.dump.json"),
        );
        let report = with_just_env(Some(&script), None, || {
            crate::gate::check(std::path::Path::new(REPO_ROOT))
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            report.problems.is_empty(),
            "MUT:wiring-check-entry-healthy: got {:?}",
            report.problems
        );
    }
}
