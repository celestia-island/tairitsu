//! SCSS macro for compile-time CSS generation.
//!
//! This macro compiles a SCSS file to CSS at compile time with the grass
//! compiler and hands the caller the resulting stylesheet as a `&'static str`.
//!
//! # Features
//! - Full SCSS syntax support via grass compiler
//! - File sources only: `file: "..."` or a bare `"..."` string literal, both
//!   resolved relative to the crate root
//! - The compiled CSS is emitted verbatim -- class names are never rewritten
//!   (the old CSS-Modules-style hashing and `scope:` isolation were removed;
//!   `no_hash` is still accepted as a no-op for existing call sites)
//! - The returned `class_map` is always empty; the tuple shape is kept
//!   because callers bind it
//! - Every sheet the entry `@use`/`@import`s is re-emitted through
//!   `include_str!`, so cargo re-expands on SCSS-only edits
//! - Compilation failure is a hard compile error at the call site (never a
//!   silent `/* CSS generation failed */` comment in the output)
//!
//! # Example
//! ```ignore
//! // From file (relative to crate root)
//! let (css, class_map) = scss! { file: "styles/main.scss" };
//!
//! // A bare string literal is the same file form
//! let (css, _) = scss! { "styles/main.scss" };
//!
//! // `no_hash` is accepted for compatibility but has no effect: the CSS is
//! // always compiled verbatim and `class_map` is always empty.
//! let (css, _) = scss! { file: "styles/global.scss", no_hash };
//! ```

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;

/// Input for the scss! macro.
#[derive(Debug)]
pub struct ScssInput {
    /// File path of the sheet, relative to the crate root.
    path: String,
}

impl syn::parse::Parse for ScssInput {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let lookahead = input.lookahead1();

        let path = if lookahead.peek(syn::Ident) {
            let ident: syn::Ident = input.parse()?;
            if ident != "file" {
                return Err(syn::Error::new(
                    ident.span(),
                    "expected `file:` or a file path string literal",
                ));
            }
            input.parse::<syn::Token![:]>()?;
            let path: syn::LitStr = input.parse()?;
            path.value()
        } else if lookahead.peek(syn::LitStr) {
            // A bare string literal is the file path (the packager stylesheet
            // extractor has always read this form as a file).
            let path: syn::LitStr = input.parse()?;
            path.value()
        } else {
            return Err(lookahead.error());
        };

        parse_options(input)?;

        Ok(ScssInput { path })
    }
}

/// Parse optional trailing options. `no_hash` is accepted as a no-op -- the
/// macro compiles verbatim now, but existing call sites still spell it.
/// Everything else is rejected outright, so a removed `scope:` cannot be
/// mistaken for a working option.
fn parse_options(input: syn::parse::ParseStream) -> syn::Result<()> {
    while !input.is_empty() {
        input.parse::<syn::Token![,]>()?;
        if input.is_empty() {
            break;
        }

        let ident: syn::Ident = input.parse()?;
        if ident != "no_hash" {
            return Err(syn::Error::new(
                ident.span(),
                "unknown scss! option; expected `no_hash`",
            ));
        }
    }

    Ok(())
}

/// Expands the scss! macro.
pub fn expand_scss(input: TokenStream) -> TokenStream {
    let scss_input = syn::parse_macro_input!(input as ScssInput);

    TokenStream::from(expand_file_scss(&scss_input.path))
}

/// A grass failure is a hard compile error at the macro call site -- never a
/// silent comment inside the emitted CSS. (The old
/// `/* CSS generation failed: ... */` placeholder shipped unstyled builds
/// that compiled green.) The message names the origin and carries grass's own
/// diagnostic with its line/column.
fn scss_error(origin: &str, err: &str) -> TokenStream2 {
    let msg = format!("scss!: SCSS compilation failed for {origin}:\n{err}");
    quote! { ::core::compile_error!(#msg) }
}

/// Walk up from a crate root looking for hikari-theme's `styles/` directory.
///
/// Covers two layouts:
/// - Monorepo: `packages/theme/styles/` is a sibling of `packages/components/`.
/// - crates.io registry: `hikari-theme-<ver>/styles/` is a sibling of
///   `hikari-components-<ver>/` inside the same index directory.
fn discover_theme_styles_paths(crate_root: &str) -> Vec<std::path::PathBuf> {
    let root = std::path::Path::new(crate_root);
    let mut paths = Vec::new();

    // Monorepo: `../theme/styles` from `packages/components/`.
    let parent = root.parent().unwrap_or(root);
    let workspace_theme = parent.join("theme").join("styles");
    if workspace_theme.is_dir() {
        paths.push(workspace_theme);
    }

    // crates.io registry: both `hikari-theme-<ver>` and
    // `hikari-components-<ver>` are siblings under the same index dir.
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let name_str = entry.file_name().to_string_lossy().into_owned();
            if name_str.starts_with("hikari-theme-") {
                let styles = entry.path().join("styles");
                if styles.is_dir() {
                    paths.push(styles);
                    break;
                }
            }
        }
    }

    paths
}

/// The load-path set for a file-based sheet: the sheet's own directory
/// (relative @use/@import resolution), the crate root, then the theme
/// styles discovery walk. Shared by scss!'s file form and include_scss!.
pub(crate) fn file_load_paths(
    full_path: &std::path::Path,
    crate_root: &str,
) -> Vec<std::path::PathBuf> {
    let mut load_paths: Vec<std::path::PathBuf> = Vec::new();
    if let Some(parent) = full_path.parent() {
        load_paths.push(parent.to_path_buf());
    }
    load_paths.push(std::path::PathBuf::from(crate_root));
    for load_path in discover_theme_styles_paths(crate_root) {
        load_paths.push(load_path);
    }
    load_paths
}

/// Expand a file-based sheet: compile it from disk with grass and wrap the
/// generated CSS in dependency tracking.
fn expand_file_scss(path: &str) -> TokenStream2 {
    let crate_root = match std::env::var("CARGO_MANIFEST_DIR") {
        Ok(v) => v,
        Err(_) => {
            return quote! { ::core::compile_error!("CARGO_MANIFEST_DIR not set — cannot resolve SCSS file path") }
        }
    };

    let full_path = std::path::Path::new(&crate_root).join(path);

    // A missing sheet must be a compile error naming the path: grass's own
    // IO error carries the OS text but not the sheet it tried to read.
    if !full_path.is_file() {
        let error_msg = format!(
            "Failed to read SCSS file '{}': not found (resolved to '{}')",
            path,
            full_path.display()
        );
        return quote! {
            ::core::compile_error!(#error_msg)
        };
    }

    let origin = format!("file \"{path}\"");
    let css = match compile_scss_file(&full_path, &crate_root) {
        Ok(css) => css,
        Err(err) => return scss_error(&origin, &err),
    };
    wrap_with_dep_tracking(&full_path, generate_output(css))
}

/// Re-emit the entry file -- and every `.scss` partial beside it -- through
/// `include_str!` so rustc lists them in the crate's dep-info.
///
/// Without this, cargo's fingerprint sees no `.rs` change and silently
/// reuses stale CSS from a previous compile. The ENTRY alone is not enough:
/// measured on cargo/rustc 1.100 in an isolated crate, editing a partial
/// that a `@use` pulled in did NOT re-trigger expansion and the stale CSS
/// shipped (dep-info named only the entry). Tracking only the entry's own
/// DIRECTORY was the first fix and is also not enough: a `@use
/// "../styles/polyfill"` resolves OUTSIDE that directory, and infra-b
/// measured 71 of hikari's 183 sheets pulling a parent/child-directory
/// partial -- editing those went stale while the bundle channel refreshed,
/// so the two channels silently diverged.
///
/// The closure below follows every `@use`/`@forward`/`@import` URL from the
/// entry, resolving relative to the importing file first and then to the
/// same load paths grass uses, so what is tracked is exactly what grass
/// reads. Sibling `.scss` files in the entry's directory are still tracked
/// (a bare `@use "vars"` may name `_vars.scss` and the URL forms are
/// many), but nothing beyond one directory is swept in blindly.
pub(crate) fn tracked_sheet_files(full_path: &std::path::Path) -> Vec<String> {
    let crate_root = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    tracked_sheet_files_in(full_path, &crate_root)
}

/// The closure walk with an explicit crate root (tests pass one instead of
/// touching the process-wide CARGO_MANIFEST_DIR, which cargo itself sets).
fn tracked_sheet_files_in(full_path: &std::path::Path, crate_root: &str) -> Vec<String> {
    let mut tracked: Vec<String> = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = Default::default();
    let mut queue: Vec<std::path::PathBuf> = vec![full_path.to_path_buf()];
    while let Some(file) = queue.pop() {
        let key = std::fs::canonicalize(&file)
            .map(|c| c.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| file.to_string_lossy().replace('\\', "/"));
        if !seen.insert(key.clone()) {
            continue;
        }
        tracked.push(key);
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        for url in at_rule_urls(&source) {
            if let Some(resolved) = resolve_sheet_url(&file, &url, crate_root) {
                queue.push(resolved);
            }
        }
    }
    // Siblings of the entry: a bare `@use "vars"` resolves to
    // `_vars.scss` in the same directory, and rather than reproduce every
    // URL form grass accepts, every sibling is tracked too.
    if let Some(dir) = full_path.parent() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut siblings: Vec<String> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|ext| ext == "scss"))
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect();
            siblings.sort();
            for sib in siblings {
                if seen.insert(sib.clone()) {
                    tracked.push(sib);
                }
            }
        }
    }
    tracked
}

/// Every URL named by `@use`, `@forward` or `@import` in `source`.
fn at_rule_urls(source: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find('@') {
        let after = &rest[at + 1..];
        let name_len = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(after.len());
        let name = &after[..name_len];
        let body_start = at + 1 + name_len;
        let semi = rest[body_start..].find(';').map(|i| body_start + i);
        let brace = rest[body_start..].find('{').map(|i| body_start + i);
        let end = match (semi, brace) {
            (Some(s), Some(b)) => s.min(b),
            (Some(s), None) => s,
            (None, Some(b)) => b,
            (None, None) => rest.len(),
        };
        if matches!(name, "use" | "forward" | "import") {
            let body = &rest[body_start..end];
            // Every quoted string in the body: a legacy `@import "a", "b";`
            // names several sheets and grass reads all of them (rv209a S1:
            // reading only the first left `_second.scss` stale).
            let mut rest_body = body;
            while let Some(q) = rest_body.find(['\"', '\'']) {
                let quote = rest_body.as_bytes()[q] as char;
                let Some(close) = rest_body[q + 1..].find(quote) else {
                    break;
                };
                urls.push(rest_body[q + 1..q + 1 + close].to_string());
                rest_body = &rest_body[q + 1 + close + 1..];
            }
        }
        rest = &rest[end.max(body_start)..];
        if rest.is_empty() {
            break;
        }
    }
    urls
}

/// Resolve a sheet URL the way grass does: relative to the importing file,
/// then through the load paths; honouring the `_partial` and `.scss`
/// conventions.
fn resolve_sheet_url(
    from: &std::path::Path,
    url: &str,
    crate_root: &str,
) -> Option<std::path::PathBuf> {
    if url.starts_with("scheme:") || url.contains("://") || url.starts_with("//") {
        return None;
    }
    let base = from.parent().unwrap_or(std::path::Path::new("."));
    // grass resolves `.sass` and `.css` partials as well as `.scss`, and
    // honours absolute paths and the `~/pkg` webjockeys form; the tracker
    // must probe every shape grass reads or the sheet goes stale (rv209a
    // S2: a `_legacy.sass` or `sheet.css` partial was never tracked).
    // grass's own probe order (try_path_with_extensions): `.import.<ext>`
    // first, then the bare stem; within each, sass before scss before css.
    // A different order names a file grass did not read when two shapes
    // coexist (rv209c S2: `_e.scss` shadowed the `_e.sass` grass reads).
    let exts = ["sass", "scss", "css"];
    let candidates = |dir: &std::path::Path| -> Vec<std::path::PathBuf> {
        let mut v = Vec::new();
        let rel = std::path::Path::new(url);
        let file_name = rel
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let mut probe = |p: std::path::PathBuf| {
            if p.is_file() {
                v.push(p);
            }
        };
        // Phase 1: `<stem>.import.<ext>`, in grass's extension order.
        for ext in exts {
            probe(dir.join(format!("{url}.import.{ext}")));
            probe(dir.join(format!("_{url}.import.{ext}")));
        }
        // Phase 2: bare stem / partial-prefixed / index, same extension order.
        for ext in exts {
            probe(dir.join(rel).with_extension(ext));
            // The flat `_<stem>` probe is relative to `dir` ONLY when the
            // url names no directory of its own: with `@use "pkg/thing"`
            // grass looks for `<loadpath>/pkg/_thing.scss`, never
            // `<importing dir>/_thing.scss`. Probing the latter short-
            // circuited the load-path search and tracked a file grass never
            // reads while the real one went stale (rv209b S1).
            if !url.contains('/') {
                probe(dir.join(format!("_{file_name}.{ext}")));
            }
            probe(dir.join(format!("{}.{}", url.trim_end_matches(".scss"), ext)));
            probe(
                dir.join(rel.with_file_name(format!("_{file_name}")))
                    .with_extension(ext),
            );
            probe(dir.join(format!("{}/index.{ext}", url)));
            probe(dir.join(format!("{}/_index.{ext}", url)));
        }
        probe(dir.join(rel));
        v
    };
    // Absolute and `~/pkg/x` URLs resolve against the load paths (where a
    // literal `~` directory or a pkg root may live), not against the
    // importing file; a bare absolute path is probed as-is first.
    if std::path::Path::new(url).is_absolute() {
        let p = std::path::PathBuf::from(url);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(hit) = candidates(base).into_iter().next() {
        return Some(hit);
    }
    for root in file_load_paths(from, crate_root) {
        if let Some(hit) = candidates(&root).into_iter().next() {
            return Some(hit);
        }
    }
    None
}
fn wrap_with_dep_tracking(full_path: &std::path::Path, output: TokenStream2) -> TokenStream2 {
    let tracked = tracked_sheet_files(full_path);
    let tracked_literals: Vec<proc_macro2::Literal> = tracked
        .iter()
        .map(|p| proc_macro2::Literal::string(p))
        .collect();
    quote! {
        {
            const _: &[&'static str] = &[#(include_str!(#tracked_literals)),*];
            #output
        }
    }
}

/// Generate the output token stream: the CSS plus the class map.
///
/// Class names are compiled verbatim now, so the map is always empty. The
/// tuple shape is kept because callers bind it (hikari reads `.0`).
fn generate_output(css: String) -> TokenStream2 {
    quote! {
        {
            let css: &'static str = #css;
            let class_map: std::collections::HashMap<&'static str, &'static str> =
                std::collections::HashMap::new();
            (css, class_map)
        }
    }
}

/// Compile one sheet from disk with grass.
///
/// Reading through `from_path` (never `from_string`) is load-bearing: grass
/// resolves relative `@use`/`@import` urls against the real file directory,
/// including extension-qualified urls (`@use "../theme/variables.scss"`),
/// which its load-path fallback skips.
fn compile_scss_file(full_path: &std::path::Path, crate_root: &str) -> Result<String, String> {
    let load_paths = file_load_paths(full_path, crate_root);
    let options = grass::Options::default().load_paths(&load_paths);
    grass::from_path(full_path, &options).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Inline SCSS is gone from the macro, so every fixture is a real sheet in
    /// its own temp directory. The tag names the test; the counter keeps
    /// repeated calls inside one test apart and the process id keeps parallel
    /// test binaries apart.
    fn temp_dir(tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "tairitsu-scss-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Compile `source` as a sheet in a fresh temp directory and return the CSS.
    fn compile_source(tag: &str, source: &str) -> String {
        let dir = temp_dir(tag);
        let sheet = dir.join("fixture.scss");
        std::fs::write(&sheet, source).unwrap();
        let css =
            compile_scss_file(&sheet, dir.to_str().unwrap()).expect("fixture SCSS must compile");
        std::fs::remove_dir_all(&dir).ok();
        css
    }

    #[test]
    fn test_custom_property_values_are_verbatim() {
        // Custom property values are arbitrary token sequences: a dot inside
        // `--x: a.b` is data, not a selector. Compilation is verbatim now, and
        // this test pins that the macro never rewrites what grass emitted.
        let css = compile_source(
            "custom-props",
            ":root { --x: a.b; } .wrap { --y: c.d; color: var(--y); } .real { color: red; }",
        );
        assert!(css.contains("--x: a.b"), "got: {css}");
        assert!(css.contains("--y: c.d"), "got: {css}");
        assert!(css.contains("var(--y)"), "got: {css}");
        assert!(css.contains(".wrap"), "got: {css}");
        assert!(css.contains(".real"), "got: {css}");

        // A comment before the declaration must not break the value.
        let commented = compile_source(
            "custom-props-comment",
            ".a { color: red; /* note */ --x: a.b; }",
        );
        assert!(commented.contains("--x: a.b;"), "got: {commented}");

        // An at-rule prelude containing --ident: is a style query, not a
        // declaration: it must survive verbatim.
        let at_rule = compile_source(
            "custom-props-at",
            "@supports (--css: variables) { .a { color: red } }",
        );
        assert!(at_rule.contains("(--css: variables)"), "got: {at_rule}");
        assert!(at_rule.contains(".a"), "got: {at_rule}");

        // Consecutive declarations in one block both survive.
        let consecutive =
            compile_source("custom-props-consecutive", ":root { --x: a.b; --y: c.d; }");
        assert!(consecutive.contains("--x: a.b;"), "got: {consecutive}");
        assert!(consecutive.contains("--y: c.d;"), "got: {consecutive}");

        // url(https://...) -- the // inside is DATA, not a comment; the sheet
        // must compile and the url must survive.
        let url_sheet = compile_source(
            "custom-props-url",
            ".a { --img: url(https://cdn.example.com/x.png); } .b { color: red }",
        );
        assert!(
            url_sheet.contains("url(https://cdn.example.com/x.png)"),
            "got: {url_sheet}"
        );
        assert!(url_sheet.contains(".b"), "got: {url_sheet}");

        // data URIs carry ; inside parens: they must stay verbatim.
        let data_sheet = compile_source(
            "custom-props-data",
            ".g { --bg: url(data:image/png;base64,AA.BB); }",
        );
        assert!(
            data_sheet.contains("url(data:image/png;base64,AA.BB)"),
            "got: {data_sheet}"
        );

        // A block comment inside the value is still part of the value.
        let commented_value = compile_source(
            "custom-props-inline-comment",
            ".d { --x: red /* a;b */ more.f; }",
        );
        assert!(commented_value.contains("more.f"), "got: {commented_value}");

        // A string inside a custom property value is verbatim, including any
        // ; or . inside it.
        let strung = compile_source("custom-props-string", ".a { --x: \"a;b.c\"; }");
        assert!(strung.contains("\"a;b.c\""), "got: {strung}");
    }

    #[test]
    fn test_mid_compound_parent_selector_is_a_hard_error() {
        // The removed class-name rewriter split `.foo&.bar` into two hashed
        // names. Nothing rewrites selectors now, so the shape reaches grass,
        // which rejects it: the failure must be a compile_error at the call
        // site, never a silent comment inside the emitted CSS.
        let dir = temp_dir("mid-compound");
        let sheet = dir.join("sheet.scss");
        std::fs::write(&sheet, ".foo&.bar { color: red; }").unwrap();
        let tokens = expand_file_scss(sheet.to_str().unwrap()).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(!tokens.contains("CSS generation failed"), "got: {tokens}");
    }

    #[test]
    fn test_file_failure_names_the_real_file() {
        // File sources compile through from_path, so a failure diagnostic
        // must keep naming the real sheet (never a synthetic ./stdin) and
        // carry the grass diagnostic.
        let dir = temp_dir("bad-file");
        let bad = dir.join("bad.scss");
        std::fs::write(&bad, ".a { color: $nope; }").unwrap();
        let tokens = expand_file_scss(bad.to_str().unwrap()).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("bad.scss"), "got: {tokens}");
        assert!(tokens.contains("nope"), "got: {tokens}");
    }

    #[test]
    fn test_missing_file_is_a_compile_error_naming_the_path() {
        let tokens = expand_file_scss("no-such-sheet.scss").to_string();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("no-such-sheet.scss"), "got: {tokens}");
        assert!(tokens.contains("not found (resolved to"), "got: {tokens}");
    }

    #[test]
    fn test_file_expansion_failure_is_a_compile_error() {
        // Pins the file call site: a broken sheet reached through file: must
        // hard-fail with the real path in the message.
        let dir = temp_dir("broken-expansion");
        let bad = dir.join("bad.scss");
        std::fs::write(&bad, ".a { color: $nope; }").unwrap();
        let tokens = expand_file_scss(bad.to_str().unwrap()).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("bad.scss"), "got: {tokens}");
        assert!(!tokens.contains("CSS generation failed"), "got: {tokens}");
    }

    #[test]
    fn test_file_expansion_success_keeps_dep_tracking() {
        // The success path must route the sheet through include_str! so
        // SCSS-only edits retrigger expansion (the dep-tracking wrap is the
        // regression that once shipped stale CSS).
        let dir = temp_dir("dep-tracking-expansion");
        let ok = dir.join("ok.scss");
        std::fs::write(&ok, ".a { color: red; }").unwrap();
        let tokens = expand_file_scss(ok.to_str().unwrap()).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("include_str"), "got: {tokens}");
        assert!(tokens.contains("ok.scss"), "got: {tokens}");
    }

    #[test]
    fn test_bare_string_literal_is_a_file_path() {
        // The packager stylesheet extractor has always read the bare-literal
        // form as a file path; inline content is gone, so nothing is sniffed
        // and any bare string is a path.
        let input: ScssInput = syn::parse_str("\"styles/main.scss\"").unwrap();
        assert_eq!(input.path, "styles/main.scss");
        let input: ScssInput = syn::parse_str("\"g.scss\"").unwrap();
        assert_eq!(input.path, "g.scss");
    }

    #[test]
    fn test_removed_options_and_inline_forms_are_rejected() {
        // `scope:` is gone: a call site still spelling it must fail loudly
        // instead of silently compiling without the isolation it asked for.
        let scope_err = syn::parse_str::<ScssInput>("file: \"x.scss\", scope: \"S\"").unwrap_err();
        assert!(
            scope_err.to_string().contains("unknown scss! option"),
            "got: {scope_err}"
        );
        assert!(syn::parse_str::<ScssInput>("scope: \"S\", \"x.scss\"").is_err());
        // Inline SCSS (a bare token stream) is no longer an accepted form.
        assert!(syn::parse_str::<ScssInput>(".a { color: red }").is_err());
        // `no_hash` is still accepted as a no-op, with or without a trailing
        // comma, and the file: form still parses.
        let input: ScssInput = syn::parse_str("file: \"x.scss\", no_hash").unwrap();
        assert_eq!(input.path, "x.scss");
        let input: ScssInput = syn::parse_str("file: \"x.scss\", no_hash,").unwrap();
        assert_eq!(input.path, "x.scss");
    }

    #[test]
    fn test_compile_failure_is_a_hard_error() {
        // Regression: a grass failure used to emit
        // `/* CSS generation failed: ... */` as the CSS and compile green --
        // shipping unstyled builds. It must be a hard error carrying the grass
        // diagnostic against the author source.
        let dir = temp_dir("hard-error");
        let sheet = dir.join("broken.scss");
        std::fs::write(&sheet, ".button { color: $no_such_var; }").unwrap();
        let err =
            compile_scss_file(&sheet, dir.to_str().unwrap()).expect_err("broken SCSS must fail");
        std::fs::remove_dir_all(&dir).ok();
        assert!(err.contains("no_such_var"), "got: {err}");
        assert!(
            err.contains(".button { color: $no_such_var; }"),
            "the diagnostic must quote the author source, got: {err}"
        );

        // The token-level failure path emits a real compile_error! naming the
        // origin, never a CSS comment.
        let tokens = scss_error("file \"broken.scss\"", &err).to_string();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("broken.scss"), "got: {tokens}");
        assert!(tokens.contains("no_such_var"), "got: {tokens}");
        assert!(!tokens.contains("CSS generation failed"), "got: {tokens}");
    }

    #[test]
    fn test_expansion_carries_an_empty_class_map() {
        // Callers bind the (css, class_map) tuple; class names are verbatim
        // now, so the map is constructed empty and never populated.
        let dir = temp_dir("empty-class-map");
        let sheet = dir.join("plain.scss");
        std::fs::write(&sheet, ".a { color: red; }").unwrap();
        let tokens = expand_file_scss(sheet.to_str().unwrap()).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("HashMap :: new"), "got: {tokens}");
        assert!(
            !tokens.contains(". insert"),
            "the map is never populated: {tokens}"
        );
        assert!(tokens.contains(".a"), "got: {tokens}");
        assert!(
            !tokens.contains(".a_"),
            "the file path compiles verbatim: {tokens}"
        );
    }

    #[test]
    fn test_compile_basic_scss() {
        let css = compile_source("basic", ".button { background: blue; color: white; }");
        assert!(css.contains("background: blue"), "got: {css}");
        assert!(css.contains("color: white"), "got: {css}");
        assert!(css.contains(".button"), "class kept verbatim, got: {css}");
    }

    #[test]
    fn test_nested_scss() {
        let css = compile_source(
            "nested",
            ".container { width: 100%; .item { padding: 8px; } }",
        );
        assert!(css.contains("width: 100%"), "got: {css}");
        assert!(css.contains(".container .item"), "got: {css}");
        assert!(css.contains("padding: 8px"), "got: {css}");
    }

    #[test]
    fn test_url_with_dots() {
        // url payloads are data, never class selectors: the compiled CSS must
        // keep the url and the class verbatim.
        let css = compile_source(
            "url-with-dots",
            ".card { background-image: url(http://example.com/image.png); }",
        );
        assert!(
            css.contains("url(http://example.com/image.png)"),
            "got: {css}"
        );
        assert!(css.contains(".card"), "got: {css}");
        assert!(
            !css.contains("image.png_"),
            "the url must not be rewritten, got: {css}"
        );
    }

    #[test]
    fn test_chained_selectors() {
        let css = compile_source("chained-selectors", ".foo.bar { color: red; }");
        assert!(css.contains(".foo.bar"), "got: {css}");
    }

    #[test]
    fn test_source_is_compiled_verbatim() {
        // Compilation is verbatim unconditionally now (the old no_hash branch
        // is the only behaviour left): class names and decimal literals come
        // out as written and no hash suffix is appended.
        let css = compile_source(
            "verbatim",
            "$code-bg: #131e32; .button { background: rgba(122, 162, 247, 0.08); }",
        );
        assert!(css.contains(".button"), "class kept verbatim, got: {css}");
        assert!(css.contains("0.08"), "decimal kept verbatim, got: {css}");
        assert!(!css.contains(".button_"), "no hash suffix, got: {css}");
    }

    #[test]
    fn test_file_load_paths_resolves_relative_partials() {
        // rv-tair-r3 S3-3: file_load_paths is load-bearing for both macros
        // (sheet dir + crate root + theme walk); dropping the sheet dir
        // breaks relative @use resolution -- this test pins that.
        // rv-tair-r3: the sheet must live in a SUBDIRECTORY of crate_root, or
        // crate_root alone satisfies every assertion and the pin is vacuous.
        let root = std::env::temp_dir().join(format!("tairitsu-lp-{}", std::process::id()));
        let dir = root.join("styles");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("_vars.scss"), "$c: #131e32;").unwrap();
        let sheet = dir.join("sheet.scss");
        std::fs::write(&sheet, "@use 'vars'; .card { background: vars.$c; }").unwrap();
        let paths = file_load_paths(&sheet, root.to_str().expect("utf-8 temp"));
        assert_eq!(
            paths.first(),
            Some(&dir),
            "sheet dir must be the first load path, got: {paths:?}"
        );
        let options = grass::Options::default().load_paths(&paths);
        let css = grass::from_path(&sheet, &options).expect("sheet must compile");
        assert!(css.contains("#131e32"), "got: {css}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn test_dep_tracking_tracks_sibling_partials() {
        // Measured defect (rv205a/rv205c, isolated crate): tracking only the
        // entry let a partial-only edit keep stale CSS, because dep-info
        // named just the entry. tracked_sheet_files must therefore cover the
        // entry AND its sibling .scss partials (over-tracking costs one
        // recompile; under-tracking ships stale styles).
        let dir = std::env::temp_dir().join(format!("tairitsu-dep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = dir.join("sheet.scss");
        std::fs::write(&sheet, "@use 'vars'; .a { color: red; }").unwrap();
        std::fs::write(dir.join("_vars.scss"), "$c: #131e32;").unwrap();
        std::fs::write(dir.join("zzz.scss"), ".b { color: blue; }").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a sheet").unwrap();
        let tracked = tracked_sheet_files(&sheet);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(
            tracked.len(),
            3,
            "entry + two .scss siblings, got: {tracked:?}"
        );
        assert!(
            tracked[0].ends_with("sheet.scss"),
            "entry first, got: {tracked:?}"
        );
        assert!(
            tracked.iter().any(|p| p.ends_with("_vars.scss")),
            "the partial must be tracked or its edits ship stale CSS, got: {tracked:?}"
        );
        assert!(
            tracked[1].ends_with("_vars.scss"),
            "siblings are SORTED so token output is reproducible across filesystems, got: {tracked:?} (the fixture name zzz.scss is chosen so readdir order CONTRADICTS sorted order -- with an alphabetical pair this assertion is vacuous)"
        );
        assert!(
            tracked[2].ends_with("zzz.scss"),
            "sorted order, got: {tracked:?}"
        );
        assert!(
            tracked.iter().any(|p| p.ends_with("zzz.scss")),
            "sibling sheets are tracked too, got: {tracked:?}"
        );
        assert!(
            !tracked.iter().any(|p| p.ends_with("notes.txt")),
            "only .scss files are tracked, got: {tracked:?}"
        );
    }

    #[test]
    fn test_dep_tracking_follows_at_use_closure_across_directories() {
        // infra-b measured the gap this closes: 71 of hikari's 183 sheets
        // `@use "../styles/polyfill"` or `"../tokens"` -- a parent- or
        // child-directory partial. Editing those went stale (dep-info named
        // only the entry's own directory) while the bundle channel refreshed,
        // so the two CSS channels silently diverged.
        let root = std::env::temp_dir().join(format!("tairitsu-closure-{}", std::process::id()));
        let comps = root.join("vue-mirror/components");
        let shared = root.join("vue-mirror/styles");
        let parts = comps.join("parts");
        std::fs::create_dir_all(&parts).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        let sheet = comps.join("HkWidget.scss");
        std::fs::write(
            &sheet,
            "@use \"../styles/polyfill\"; @use \"parts/deep\"; .a { color: red; }",
        )
        .unwrap();
        std::fs::write(shared.join("_polyfill.scss"), ".p { color: blue; }").unwrap();
        std::fs::write(shared.join("_unrelated.scss"), ".u { color: green; }").unwrap();
        std::fs::write(parts.join("_deep.scss"), ".d { color: black; }").unwrap();
        let tracked = tracked_sheet_files(&sheet);
        std::fs::remove_dir_all(&root).ok();
        let names: Vec<String> = tracked
            .iter()
            .map(|p| {
                std::path::Path::new(p)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();
        assert!(
            names.contains(&"_polyfill.scss".to_string()),
            "parent-dir partial must be tracked, got: {names:?}"
        );
        assert!(
            names.contains(&"_deep.scss".to_string()),
            "child-dir partial must be tracked, got: {names:?}"
        );
        assert!(
            !names.contains(&"_unrelated.scss".to_string()),
            "a sibling of the parent-dir partial that nothing @uses must NOT be swept in, got: {names:?}"
        );
    }

    #[test]
    fn test_at_rule_urls_reads_every_url_of_a_comma_import() {
        // rv209a S1: a legacy `@import "a", "b";` names several sheets and
        // grass reads all of them; reading only the first left the rest stale.
        assert_eq!(
            at_rule_urls("@import \"../vendor/first\", \"../vendor/second\";"),
            vec!["../vendor/first", "../vendor/second"]
        );
    }

    #[test]
    fn test_resolve_sheet_url_probes_every_shape_grass_reads() {
        // rv209a S2: grass resolves .sass/.css partials, absolute paths and
        // the ~/pkg form -- each was stale under the .scss-only prober.
        let root = std::env::temp_dir().join(format!("tairitsu-shape-{}", std::process::id()));
        let vendor = root.join("vendor");
        let pkg = root.join("~/legacy");
        std::fs::create_dir_all(&vendor).unwrap();
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(vendor.join("_legacy.sass"), ".a\n  color: red\n").unwrap();
        std::fs::write(vendor.join("sheet.css"), ".b { color: blue }").unwrap();
        std::fs::write(pkg.join("_tilde.scss"), ".c { color: green }").unwrap();
        let from = vendor.join("entry.scss");
        std::fs::write(&from, "").unwrap();
        let sass = resolve_sheet_url(&from, "legacy", root.to_str().unwrap());
        let css = resolve_sheet_url(&from, "sheet.css", root.to_str().unwrap());
        let abs_hit = resolve_sheet_url(
            &from,
            vendor.join("_legacy.sass").to_str().unwrap(),
            root.to_str().unwrap(),
        );
        let tilde = resolve_sheet_url(&from, "~/legacy/tilde", root.to_str().unwrap());
        let seen = format!("{sass:?} | {css:?} | {abs_hit:?} | {tilde:?}");
        let sass_ok = sass.is_some_and(|p| p.ends_with("_legacy.sass"));
        let css_ok = css.is_some_and(|p| p.ends_with("sheet.css"));
        let abs_ok = abs_hit.is_some_and(|p| p.ends_with("_legacy.sass"));
        let tilde_ok = tilde.is_some_and(|p| p.ends_with("_tilde.scss"));
        std::fs::remove_dir_all(&root).ok();
        assert!(sass_ok && css_ok && abs_ok && tilde_ok, "got: {seen}");
    }

    #[test]
    fn test_closure_resolves_relative_to_the_importing_file_and_via_load_paths() {
        // rv209a MUT2/MUT11 were alive: neither "relative to the importing
        // file first" nor load-path-only resolution was pinned.
        let root = std::env::temp_dir().join(format!("tairitsu-rel-{}", std::process::id()));
        let a = root.join("sheets/a");
        let b = root.join("sheets/b");
        let shared = root.join("pkg/lib");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        // same-named partial in two sibling dirs: only importing-file-relative
        // resolution can tell them apart
        std::fs::write(a.join("_peer.scss"), ".from-a {}").unwrap();
        std::fs::write(b.join("_peer.scss"), ".from-b {}").unwrap();
        std::fs::write(shared.join("_shared.scss"), ".shared {}").unwrap();
        let entry_a = a.join("EntryA.scss");
        std::fs::write(&entry_a, "@use \"peer\"; @use \"pkg/lib/shared\";").unwrap();
        // explicit crate root instead of the process-wide CARGO_MANIFEST_DIR
        // (cargo sets it for the test run; mutating it here would poison
        // every parallel test).
        let tracked = tracked_sheet_files_in(&entry_a, root.to_str().unwrap());
        std::fs::remove_dir_all(&root).ok();
        assert!(
            tracked.iter().any(|p| p.ends_with("a/_peer.scss")),
            "must resolve `peer` relative to the IMPORTING file (a/), not the entry's siblings or cwd, got: {tracked:?}"
        );
        assert!(
            !tracked.iter().any(|p| p.ends_with("b/_peer.scss")),
            "the b/ partial is not reachable from a/ -- got: {tracked:?}"
        );
        assert!(
            tracked.iter().any(|p| p.ends_with("_shared.scss")),
            "a load-path-only URL (crate root + pkg/lib/shared) must resolve, got: {tracked:?}"
        );
    }
    #[test]
    fn test_closure_resolves_relative_to_the_importing_file_at_depth_two() {
        // rv209a MUT11 stayed alive at depth 1 (the importing file IS the
        // entry there, so entry-relative looks identical). At depth 2 the
        // importing file b/_mid.scss sits in a DIFFERENT directory than the
        // entry: `@use "peer"` inside it must resolve to b/_peer.scss --
        // resolving against the entry would track a/_peer.scss instead and
        // leave the real dependency stale.
        let root = std::env::temp_dir().join(format!("tairitsu-depth2-{}", std::process::id()));
        let a = root.join("a");
        let b = root.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("_peer.scss"), ".decoy {}").unwrap();
        std::fs::write(b.join("_peer.scss"), ".real {}").unwrap();
        std::fs::write(b.join("_mid.scss"), "@use \"peer\";").unwrap();
        let entry = a.join("entry.scss");
        std::fs::write(&entry, "@use \"../b/mid\";").unwrap();
        let tracked = tracked_sheet_files_in(&entry, root.to_str().unwrap());
        std::fs::remove_dir_all(&root).ok();
        assert!(
            tracked.iter().any(|p| p.ends_with("b/_peer.scss")),
            "depth-2 `peer` must resolve relative to b/_mid.scss (the importing file), got: {tracked:?}"
        );
        // The a/ decoy IS swept in by the entry's sibling sweep (by design:
        // bare `@use "peer"` has many URL forms). That is over-tracking,
        // harmless; the assertion above is what kills MUT11.
    }

    #[test]
    fn test_seen_set_dedupes_dotdot_and_plain_spellings() {
        // rv209a: the `pkg/x` vs `pkg/x/index` fixture was vacuous (both
        // spellings join to the same string before canonicalising). The
        // discriminating shape is a partial that `@use`s itself through a
        // `../` path -- without canonicalising the seen key the walk
        // re-resolves the same file under ever-growing `../` spellings
        // (measured 583 entries, longest 4093 chars, across hikari).
        let root = std::env::temp_dir().join(format!("tairitsu-dedupe-{}", std::process::id()));
        let d = root.join("d");
        std::fs::create_dir_all(&d).unwrap();
        // _nest.scss mentions itself the way _polyfill.scss does.
        std::fs::write(d.join("_nest.scss"), "@use \"../d/nest\"; .n {}").unwrap();
        let entry = root.join("entry.scss");
        std::fs::write(&entry, "@use \"d/nest\";").unwrap();
        let tracked = tracked_sheet_files_in(&entry, root.to_str().unwrap());
        std::fs::remove_dir_all(&root).ok();
        let nest_hits = tracked.iter().filter(|p| p.ends_with("_nest.scss")).count();
        assert_eq!(
            nest_hits, 1,
            "the self-referencing partial must be tracked once, got: {tracked:?}"
        );
    }
    #[test]
    fn test_resolve_sheet_url_follows_grass_extension_precedence() {
        // rv209c S2: grass probes `.import.<ext>` before the bare stem and
        // `sass` before `scss`; a different order tracks a file grass never
        // reads and leaves the real one stale.
        let root = std::env::temp_dir().join(format!("tairitsu-prec-{}", std::process::id()));
        let lib = root.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("_e.sass"), ".sass {}").unwrap();
        std::fs::write(lib.join("_e.scss"), ".scss {}").unwrap();
        std::fs::write(lib.join("f.import.scss"), ".import {}").unwrap();
        std::fs::write(lib.join("_f.scss"), ".bare {}").unwrap();
        let from = lib.join("entry.scss");
        std::fs::write(&from, "").unwrap();
        let e = resolve_sheet_url(&from, "e", root.to_str().unwrap());
        let f = resolve_sheet_url(&from, "f", root.to_str().unwrap());
        let seen = format!("{e:?} | {f:?}");
        let e_ok = e.is_some_and(|p| p.ends_with("_e.sass"));
        let f_ok = f.is_some_and(|p| p.ends_with("f.import.scss"));
        std::fs::remove_dir_all(&root).ok();
        assert!(
            e_ok && f_ok,
            "grass precedence: sass over scss, .import over bare -- got: {seen}"
        );
    }

    #[test]
    fn test_flat_partial_probe_does_not_shadow_a_dotted_url() {
        // rv209b S1: `@use "pkg/thing"` with a `_thing.scss` sitting next
        // to the importing file -- grass reads pkg/thing.scss via the
        // crate-root load path; the flat probe used to pick the sibling
        // `_thing.scss` instead and the real dependency went stale.
        let root = std::env::temp_dir().join(format!("tairitsu-flat-{}", std::process::id()));
        let sheets = root.join("sheets");
        let pkg = root.join("pkg");
        std::fs::create_dir_all(&sheets).unwrap();
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(sheets.join("_thing.scss"), ".decoy {}").unwrap();
        std::fs::write(pkg.join("thing.scss"), ".real {}").unwrap();
        let entry = sheets.join("Entry.scss");
        std::fs::write(&entry, "@use \"pkg/thing\";").unwrap();
        let tracked = tracked_sheet_files_in(&entry, root.to_str().unwrap());
        std::fs::remove_dir_all(&root).ok();
        assert!(
            tracked.iter().any(|p| p.ends_with("pkg/thing.scss")),
            "the load-path target must be tracked, got: {tracked:?}"
        );
    }
    #[test]
    fn test_at_rule_urls_reads_every_form() {
        let src = "@use \"a\"; @forward 'b'; @import \"c\" screen; @use \"../d\" as *; @include ns.mixin;";
        assert_eq!(at_rule_urls(src), vec!["a", "b", "c", "../d"]);
    }
    #[test]
    fn test_use_resolves_against_load_paths() {
        let dir = temp_dir("use-load-paths");
        std::fs::write(dir.join("_vars.scss"), "$c: #131e32;").unwrap();
        let sheet = dir.join("sheet.scss");
        std::fs::write(&sheet, "@use 'vars' as v; .card { background: v.$c; }").unwrap();

        let css = compile_scss_file(&sheet, dir.to_str().unwrap()).expect("fixture compiles");

        std::fs::remove_dir_all(&dir).ok();
        assert!(css.contains("#131e32"), "got: {css}");
    }

    #[test]
    fn test_file_source_resolves_relative_use_with_extension() {
        // Regression: hikari components write
        // `@use '../../../../theme/styles/variables.scss' as vars;` -- an
        // explicit `.scss` extension, which the grass load-path fallback never
        // consults; only from_path gives it a real base directory.
        let dir = temp_dir("relative-use");
        let theme = dir.join("theme");
        let comp = dir.join("components");
        std::fs::create_dir_all(&theme).unwrap();
        std::fs::create_dir_all(&comp).unwrap();
        std::fs::write(theme.join("variables.scss"), "$c: #131e32;").unwrap();
        let main = comp.join("card.scss");
        std::fs::write(
            &main,
            "@use '../theme/variables.scss' as vars; .card { background: vars.$c; }",
        )
        .unwrap();

        let css = compile_scss_file(&main, dir.to_str().unwrap()).expect("fixture compiles");

        std::fs::remove_dir_all(&dir).ok();
        assert!(css.contains("#131e32"), "got: {css}");
    }

    #[test]
    fn test_parent_selector_and_pseudo_classes_survive() {
        // Valid SCSS only -- the old fail-silent behaviour let this fixture
        // carry inputs grass rejects. Every selector must survive verbatim.
        let css = compile_source(
            "parent-selectors",
            ".foo:hover { color: red; } .ctx { &.active { color: blue; } } :not(.baz) { opacity: 1; }",
        );

        assert!(css.contains(".foo:hover"), "got: {css}");
        assert!(css.contains(".ctx.active"), "got: {css}");
        assert!(css.contains(":not(.baz)"), "got: {css}");
    }

    #[test]
    fn test_file_source_emits_include_str_for_dep_tracking() {
        // Regression: file-based scss! used to expand without referencing
        // the source file, so cargo never rebuilt on SCSS-only edits and
        // shipped stale CSS. The expansion must route the path through
        // include_str! — rustc then lists it in dep-info.
        let output = wrap_with_dep_tracking(
            std::path::Path::new("C:\\crate\\styles\\layout.scss"),
            quote! { 1 },
        )
        .to_string();
        assert!(output.contains("include_str !"), "got: {output}");
        assert!(
            output.contains("\"C:/crate/styles/layout.scss\""),
            "backslashes normalized to forward slashes, got: {output}"
        );
    }
}
