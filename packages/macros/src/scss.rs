//! SCSS macro for compile-time CSS generation with class name hashing.
//!
//! This macro compiles SCSS content to CSS at compile time and generates
//! hashed class names for CSS Modules-style scoping.
//!
//! # Features
//! - Full SCSS syntax support via grass compiler
//! - Automatic class name hashing (CSS Modules style)
//! - Scope-based isolation
//! - Support for inline content, file paths, or resource ID lookup
//! - Compilation failure is a hard compile error at the call site (never a
//!   silent `/* CSS generation failed */` comment in the output)
//!
//! # Example
//! ```ignore
//! // Inline SCSS content
//! let (css, class_map) = scss! {
//!     .button {
//!         background: var(--primary);
//!         color: white;
//!     }
//! };
//!
//! // From file (relative to crate root)
//! let (css, class_map) = scss! { file: "styles/main.scss" };
//!
//! // With scope for isolation
//! let (css, class_map) = scss! {
//!     .container {
//!         width: 100%;
//!     },
//!     scope: "MyComponent"
//! };
//!
//! // Use hashed class names
//! let button_class = class_map.get("button").unwrap();
//! ```

use std::collections::HashMap;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use sha2::{Digest, Sha256};

/// Source of SCSS content
#[derive(Debug)]
pub enum ScssSource {
    /// Inline SCSS content
    Inline(String),
    /// File path relative to crate root
    File(String),
}

/// Input for the scss! macro
pub struct ScssInput {
    /// SCSS content source
    source: ScssSource,
    /// Optional scope for class name isolation
    scope: Option<String>,
    /// Skip CSS Modules hashing (for global CSS like site layouts).
    no_hash: bool,
}

impl syn::parse::Parse for ScssInput {
    fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
        let lookahead = input.lookahead1();

        let (source, scope, no_hash) = if lookahead.peek(syn::Ident) {
            let ident: syn::Ident = input.parse()?;

            if ident == "file" {
                input.parse::<syn::Token![:]>()?;
                let path: syn::LitStr = input.parse()?;
                let (scope, no_hash) = parse_scope(input)?;
                (ScssSource::File(path.value()), scope, no_hash)
            } else if ident == "scope" {
                // Backward compatible: `scope: "...", "<inline scss>"`.
                input.parse::<syn::Token![:]>()?;
                let scope_lit: syn::LitStr = input.parse()?;
                input.parse::<syn::Token![,]>()?;
                let lit: syn::LitStr = input.parse()?;
                (
                    ScssSource::Inline(lit.value()),
                    Some(scope_lit.value()),
                    false,
                )
            } else {
                return Err(syn::Error::new(ident.span(), "expected `file:`, `scope:`"));
            }
        } else if lookahead.peek(syn::LitStr) {
            let lit: syn::LitStr = input.parse()?;
            let content = lit.value();
            // A bare string literal ending in `.scss` is a file path (the
            // packager's stylesheet extractor has always read this form as a
            // file); anything else that looks like SCSS is inline content.
            let is_inline_scss =
                !content.ends_with(".scss") && (content.contains('{') || content.contains('.'));
            let (scope, no_hash) = parse_scope(input)?;
            let source = if is_inline_scss {
                ScssSource::Inline(content)
            } else {
                ScssSource::File(content)
            };
            (source, scope, no_hash)
        } else {
            let tts: proc_macro2::TokenStream = input.parse()?;
            let scss_content = tts.to_string();
            if scss_content.contains('{') || scss_content.starts_with('.') {
                let (scope, no_hash) = parse_scope(input)?;
                (ScssSource::Inline(scss_content), scope, no_hash)
            } else {
                return Err(lookahead.error());
            }
        };

        Ok(ScssInput {
            source,
            scope,
            no_hash,
        })
    }
}

/// Parse optional trailing `, scope: "..."` and `, no_hash`. Unknown options
/// are rejected outright — a silently ignored `no_hash` is how unhashed
/// global CSS used to end up hashed anyway.
fn parse_scope(input: syn::parse::ParseStream) -> syn::Result<(Option<String>, bool)> {
    let mut scope = None;
    let mut no_hash = false;

    while !input.is_empty() {
        input.parse::<syn::Token![,]>()?;
        if input.is_empty() {
            break;
        }

        let ident: syn::Ident = input.parse()?;
        if ident == "scope" {
            input.parse::<syn::Token![:]>()?;
            let scope_lit: syn::LitStr = input.parse()?;
            scope = Some(scope_lit.value());
        } else if ident == "no_hash" {
            no_hash = true;
        } else {
            return Err(syn::Error::new(
                ident.span(),
                "unknown scss! option; expected `scope:` or `no_hash`",
            ));
        }
    }

    Ok((scope, no_hash))
}

/// Expands the scss! macro
pub fn expand_scss(input: TokenStream) -> TokenStream {
    let scss_input = syn::parse_macro_input!(input as ScssInput);

    let expanded = match scss_input.source {
        ScssSource::Inline(content) => {
            expand_inline_scss(&content, scss_input.scope.as_deref(), scss_input.no_hash)
        }
        ScssSource::File(path) => {
            expand_file_scss(&path, scss_input.scope.as_deref(), scss_input.no_hash)
        }
    };

    TokenStream::from(expanded)
}

/// Expand inline SCSS content
fn expand_inline_scss(content: &str, scope: Option<&str>, no_hash: bool) -> TokenStream2 {
    match compile_scss_with_hashing(content, scope, no_hash) {
        Ok((css, class_map)) => generate_output(css, class_map),
        Err(err) => scss_error("inline SCSS", &err),
    }
}

/// A grass failure is a hard compile error at the macro call site — never a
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

/// Expand file-based SCSS
fn expand_file_scss(path: &str, scope: Option<&str>, no_hash: bool) -> TokenStream2 {
    let crate_root = match std::env::var("CARGO_MANIFEST_DIR") {
        Ok(v) => v,
        Err(_) => {
            return quote! { ::core::compile_error!("CARGO_MANIFEST_DIR not set — cannot resolve SCSS file path") }
        }
    };

    let full_path = std::path::Path::new(&crate_root).join(path);

    // Read the file at compile time
    let content = match std::fs::read_to_string(&full_path) {
        Ok(content) => content,
        Err(err) => {
            let error_msg = format!("Failed to read SCSS file '{}': {}", path, err);
            return quote! {
                ::core::compile_error!(#error_msg)
            };
        }
    };

    let load_paths = crate::scss::file_load_paths(&full_path, &crate_root);

    let origin = format!("file \"{path}\"");
    let (css, class_map) =
        match compile_scss_inner(&content, scope, no_hash, &load_paths, Some(&full_path)) {
            Ok(result) => result,
            Err(err) => return scss_error(&origin, &err),
        };
    wrap_with_dep_tracking(&full_path, generate_output(css, class_map))
}

/// Re-emit the entry file -- and every `.scss` partial beside it -- through
/// `include_str!` so rustc lists them in the crate's dep-info.
///
/// Without this, cargo's fingerprint sees no `.rs` change and silently
/// reuses stale CSS from a previous compile. The ENTRY alone is not enough:
/// measured on cargo/rustc 1.100 in an isolated crate, editing a partial
/// that a `@use` pulled in did NOT re-trigger expansion and the stale CSS
/// shipped (dep-info named only the entry). Every sibling `.scss` is
/// therefore tracked too -- over-tracking only costs a recompile, while
/// under-tracking ships stale styles. Tracked siblings are the sheet's own
/// directory, matching `file_load_paths`' first load path.
pub(crate) fn tracked_sheet_files(full_path: &std::path::Path) -> Vec<String> {
    let mut tracked: Vec<String> = Vec::new();
    let entry = full_path.to_string_lossy().replace('\\', "/");
    tracked.push(entry.clone());
    if let Some(dir) = full_path.parent() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut siblings: Vec<String> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|ext| ext == "scss"))
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .filter(|p| p != &entry)
                .collect();
            siblings.sort();
            tracked.extend(siblings);
        }
    }
    tracked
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

/// Generate the output token stream
fn generate_output(css: String, class_map: HashMap<String, String>) -> TokenStream2 {
    let map_entries: Vec<_> = class_map
        .into_iter()
        .map(|(original, hashed)| {
            let original_str = original.as_str();
            let hashed_str = hashed.as_str();
            quote! { (#original_str, #hashed_str) }
        })
        .collect();

    quote! {
        {
            // Explicit types: with `no_hash` (or any class-less input) the map
            // is empty, and `HashMap::from([])` cannot infer K/V otherwise.
            let css: &'static str = #css;
            let class_map: std::collections::HashMap<&'static str, &'static str> =
                std::collections::HashMap::from([
                    #(#map_entries),*
                ]);
            (css, class_map)
        }
    }
}

fn compile_scss_with_hashing(
    scss: &str,
    scope: Option<&str>,
    no_hash: bool,
) -> Result<(String, HashMap<String, String>), String> {
    compile_scss_inner(scss, scope, no_hash, &[], None)
}

fn compile_scss_inner(
    scss: &str,
    scope: Option<&str>,
    no_hash: bool,
    load_paths: &[std::path::PathBuf],
    source_path: Option<&std::path::Path>,
) -> Result<(String, HashMap<String, String>), String> {
    let mut class_map = HashMap::new();

    let processed_scss = if no_hash {
        scss.to_string()
    } else {
        let hash_input = match scope {
            Some(s) => format!("{}:{}", s, scss),
            None => scss.to_string(),
        };

        let mut hasher = Sha256::new();
        hasher.update(hash_input.as_bytes());
        let hash = hasher.finalize();
        let hash_str = hex::encode(&hash[..6]);

        process_class_names(scss, &hash_str, &mut class_map)
    };

    let options = grass::Options::default().load_paths(load_paths);
    // For untouched (no_hash) file sources, let grass read the file itself so
    // relative `@use`/`@import` urls resolve against the file's own directory.
    // `from_string` gives them a synthetic `./stdin` base instead, and grass's
    // load-path fallback is skipped entirely for extension-qualified urls
    // (its `find_import` short-circuits with a `// todo: consider load paths`).
    let compiled = match source_path {
        Some(p) if no_hash => grass::from_path(p, &options),
        _ => grass::from_string(&processed_scss, &options),
    };
    let css = compiled.map_err(|e| {
        if no_hash {
            // Compiled verbatim: grass's positions are the author's own.
            e.to_string()
        } else {
            // Positions in `e` refer to the class-hashed rewrite, not the
            // sheet as written (columns shift by the hash suffix and inline
            // sources are named ./stdin). Re-run grass on the original text
            // for a diagnostic against what the author actually wrote; if
            // that compiles, the rewriting itself broke the sheet. File
            // sources re-run through from_path so the diagnostic names the
            // real file, not ./stdin. This hint branch is
            // defensive: no reviewed natural input reproduces it at the time
            // of writing, so its wording is pinned by
            // test_rewrite_broke_message_points_at_no_hash instead of a
            // reproduced failure.
            let original = match source_path {
                Some(p) => grass::from_path(p, &options),
                _ => grass::from_string(scss, &options),
            };
            match original {
                Err(diagnostic) => diagnostic.to_string(),
                Ok(_) => rewrite_broke_message(&e.to_string()),
            }
        }
    })?;

    Ok((css, class_map))
}

/// The sheet compiles as written but the class-name rewriting breaks it.
fn rewrite_broke_message(hashed_err: &str) -> String {
    format!(
        "the sheet compiles as written, but scss!'s class-name \
         rewriting (scope hashing) breaks it:\n{hashed_err}\n\
         pass no_hash to keep class names verbatim"
    )
}

/// Rewrite class selectors to their hashed names for CSS-Modules-style
/// scoping. Everything that is *not* a class selector must survive verbatim:
///
/// - A `.` only opens a class candidate when the next character can start a
///   CSS ident (letter, `_`, `-`); a digit means a decimal literal (`0.08`,
///   `.5rem`) and the dot is passed through untouched.
/// - `//` and `/* */` comments, `'…'` / `"…"` strings, `url(…)`, and
///   interpolation `#{…}` are scanned verbatim — dots inside them are never
///   class selectors.
/// - A candidate terminated by `(` is a sass built-in function call such as
///   `map.get(…)`, not a selector, so the name is emitted unhashed.
/// - The leading dot is preserved in the output (`.foo_hash`), and *any*
///   non-ident character terminates a candidate — so `.foo&.bar`,
///   `.foo:hover`, `.foo[x]`, and `:not(.foo)` all survive intact.
fn process_class_names(scss: &str, hash: &str, class_map: &mut HashMap<String, String>) -> String {
    fn flush(
        result: &mut String,
        current: &mut String,
        hash: &str,
        map: &mut HashMap<String, String>,
    ) {
        if !current.is_empty() {
            let hashed = format!("{}_{}", current, hash);
            map.insert(current.clone(), hashed.clone());
            result.push_str(&hashed);
            current.clear();
        }
    }

    let chars: Vec<char> = scss.chars().collect();
    let n = chars.len();
    let mut result = String::with_capacity(scss.len());
    let mut current_class = String::new();
    let mut in_class = false;
    let mut in_url = false;
    let mut in_string: Option<char> = None;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut interp_depth = 0usize;
    let mut in_custom_value = false;
    let mut value_parens = 0usize;
    let mut prev_significant = ' ';

    let mut i = 0;
    while i < n {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();

        // ── verbatim states: comments, strings, url(...), #{...} ─────────
        if in_line_comment {
            result.push(ch);
            if ch == '\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            result.push(ch);
            if ch == '*' && next == Some('/') {
                result.push('/');
                i += 2;
                in_block_comment = false;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(quote) = in_string {
            result.push(ch);
            if ch == '\\' {
                if let Some(escaped) = next {
                    result.push(escaped);
                    i += 2;
                    continue;
                }
            }
            if ch == quote {
                in_string = None;
            }
            i += 1;
            continue;
        }
        if in_url {
            result.push(ch);
            if ch == ')' {
                in_url = false;
            }
            i += 1;
            continue;
        }
        if interp_depth > 0 {
            result.push(ch);
            match ch {
                '{' => interp_depth += 1,
                '}' => interp_depth -= 1,
                _ => {}
            }
            i += 1;
            continue;
        }
        if in_custom_value {
            // Custom property values are arbitrary token sequences: a .b
            // inside --x: a.b; is data, not a class selector. Block comments
            // and quoted literals inside the value are scanned inline below
            // (their ; and } must not close the value); ; or } outside them
            // closes it. Parens are tracked so url(data:...;...) survives.
            // There is deliberately NO // arm: inside a custom property value
            // // is raw data, not a comment (grass rejects it as one), and
            // treating it as one would eat url(https://...) whole.
            if ch == '(' {
                value_parens += 1;
            } else if ch == ')' && value_parens > 0 {
                value_parens -= 1;
            } else if ch == ';' || ch == '}' {
                if value_parens == 0 {
                    in_custom_value = false;
                }
            } else if ch == '/' && next == Some('*') {
                // Block comment inside the value: verbatim until */.
                result.push(ch);
                result.push('*');
                i += 2;
                while i < n {
                    let c2 = chars[i];
                    result.push(c2);
                    i += 1;
                    if c2 == '*' && i < n && chars[i] == '/' {
                        result.push('/');
                        i += 1;
                        break;
                    }
                }
                continue;
            } else if ch == '"' || ch == '\'' {
                // A quoted literal inside the value is verbatim, including
                // any ; or . inside it (the ; must not close the value).
                let quote = ch;
                result.push(ch);
                i += 1;
                while i < n {
                    let c2 = chars[i];
                    result.push(c2);
                    i += 1;
                    if c2 == '\\' && i < n {
                        result.push(chars[i]);
                        i += 1;
                        continue;
                    }
                    if c2 == quote {
                        break;
                    }
                }
                continue;
            }
            result.push(ch);
            i += 1;
            continue;
        }

        // ── inside a class candidate: accumulate ident chars, else flush ──
        if in_class {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                current_class.push(ch);
                i += 1;
                continue;
            }
            if ch == '(' {
                // `name(` — a sass built-in call like `map.get(`, not a class.
                result.push_str(&current_class);
                current_class.clear();
                in_class = false;
                result.push(ch);
                i += 1;
                continue;
            }
            flush(&mut result, &mut current_class, hash, class_map);
            in_class = false;
            // Fall through: `ch` may itself open a new state (a chained `.bar`
            // in `.foo.bar`, a string, a comment, ...).
        }

        // ── state entry ───────────────────────────────────────────────────
        if ch == '/' && next == Some('/') {
            in_line_comment = true;
            result.push(ch);
        } else if ch == '/' && next == Some('*') {
            in_block_comment = true;
            result.push(ch);
        } else if ch == '"' || ch == '\'' {
            in_string = Some(ch);
            result.push(ch);
        } else if ch == '#' && next == Some('{') {
            interp_depth = 1;
            result.push(ch);
        } else if (ch == 'u' || ch == 'U')
            && chars[i..]
                .iter()
                .take(4)
                .collect::<String>()
                .eq_ignore_ascii_case("url(")
        {
            in_url = true;
            result.push(ch);
        } else if ch == '-' && next == Some('-') {
            // `--ident :` opens a custom property declaration; its value is
            // passed through verbatim (see in_custom_value above).
            let mut j = i + 2;
            while j < n && (chars[j].is_ascii_alphanumeric() || chars[j] == '-' || chars[j] == '_')
            {
                j += 1;
            }
            let mut k = j;
            while k < n && (chars[k] == ' ' || chars[k] == '\t') {
                k += 1;
            }
            let at_declaration_start =
                prev_significant == '{' || prev_significant == ';' || prev_significant == '}';
            if j > i + 2 && k < n && chars[k] == ':' && at_declaration_start {
                in_custom_value = true;
            }
            result.push(ch);
            i += 1;
            // The generic advance below must not eat the second '-' as well.
            continue;
        } else if ch == '.' {
            // A dot only opens a class candidate when the next char can start
            // a CSS ident; a digit means a decimal literal (`0.08`, `.5rem`).
            let starts_class = next
                .map(|c| c.is_alphabetic() || c == '_' || c == '-')
                .unwrap_or(false);
            result.push('.');
            if starts_class {
                in_class = true;
                current_class.clear();
            }
        } else {
            result.push(ch);
        }
        // Comment and string characters are insignificant for the --x
        // declaration-start probe: a comment body would otherwise become the
        // remembered "previous significant" character and hide the next
        // --custom-property declaration.
        if !ch.is_whitespace() && !in_line_comment && !in_block_comment && in_string.is_none() {
            prev_significant = ch;
        }
        i += 1;
    }

    if in_class {
        flush(&mut result, &mut current_class, hash, class_map);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Most fixtures are valid SCSS; unwrap so the assertions below stay
    /// about the output, not about the Result plumbing.
    fn compile_ok(
        scss: &str,
        scope: Option<&str>,
        no_hash: bool,
    ) -> (String, HashMap<String, String>) {
        compile_scss_with_hashing(scss, scope, no_hash).expect("fixture SCSS must compile")
    }

    #[test]
    fn test_custom_property_values_are_verbatim() {
        // Regression: a .b inside a custom property VALUE used to be hashed
        // as if it were a class selector, corrupting the emitted value (and,
        // since scss! fails loudly, turning rewriter bugs into build
        // breakers). Values after a --custom-property: declaration must be
        // passed through untouched; both dashes of the name must survive;
        // declarations, nested rules and at-rule preludes around it still
        // behave normally. The golden string pins the exact output, so any
        // of those regressions (swallowed dash, hashed value, lost
        // declaration, unhashed neighbour) fails this one assertion.
        let scss = ":root { --x: a.b; } .wrap { --y: c.d; color: var(--y); } .real { color: red; }";
        let mut class_map = HashMap::new();
        let hashed = process_class_names(scss, "hh", &mut class_map);
        assert_eq!(
            hashed,
            ":root { --x: a.b; } .wrap_hh { --y: c.d; color: var(--y); } .real_hh { color: red; }"
        );
        let mut keys: Vec<_> = class_map.keys().map(|k| k.as_str()).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["real", "wrap"], "got map {class_map:?}");

        // A comment before the declaration must not break the
        // declaration-start probe (prev_significant skips comment bodies).
        let commented = ".a { color: red; /* note */ --x: a.b; }";
        let mut commented_map = HashMap::new();
        let commented_out = process_class_names(commented, "hh", &mut commented_map);
        assert!(
            commented_out.contains("--x: a.b;"),
            "comment-prefixed declaration corrupted, got: {commented_out}"
        );
        assert!(!commented_out.contains("a.b_hh"), "got: {commented_out}");
        assert_eq!(commented_map.keys().len(), 1, "got {commented_map:?}");

        // An at-rule prelude containing --ident: is a style query, not a
        // declaration: the prelude survives verbatim and the block's classes
        // still hash (the S1-2 regression shape).
        let at_rule = "@supports (--css: variables) { .a { color: red } }";
        let mut at_map = HashMap::new();
        let at_out = process_class_names(at_rule, "hh", &mut at_map);
        assert!(at_out.contains("(--css: variables)"), "got: {at_out}");
        assert!(at_out.contains(".a_hh"), "got: {at_out}");
        let mut at_keys: Vec<_> = at_map.keys().map(|k| k.as_str()).collect();
        at_keys.sort_unstable();
        assert_eq!(at_keys, vec!["a"], "got map {at_map:?}");

        // Consecutive declarations in one block keep working (the
        // declaration-start probe fires again after the first value).
        let consecutive = ":root { --x: a.b; --y: c.d; }";
        let mut con_map = HashMap::new();
        let con_out = process_class_names(consecutive, "hh", &mut con_map);
        assert!(con_out.contains("--x: a.b; --y: c.d;"), "got: {con_out}");
        assert!(con_map.is_empty(), "got {con_map:?}");

        // url(https://...) -- the // inside is DATA (grass rejects // as a
        // comment in custom property values), so no line-comment arm may eat
        // the rest of the line; the following rule must still hash.
        let url_sheet = ".a { --img: url(https://cdn.example.com/x.png); } .b { color: red }";
        let mut url_map = HashMap::new();
        let url_out = process_class_names(url_sheet, "hh", &mut url_map);
        assert!(
            url_out.contains("url(https://cdn.example.com/x.png)"),
            "got: {url_out}"
        );
        assert!(url_out.contains(".b_hh"), "got: {url_out}");
        let mut url_keys: Vec<_> = url_map.keys().map(|k| k.as_str()).collect();
        url_keys.sort_unstable();
        assert_eq!(url_keys, vec!["a", "b"], "got {url_map:?}");

        // data URIs carry ; inside parens: paren depth keeps the value alive
        // and verbatim.
        let data_sheet = ".g { --bg: url(data:image/png;base64,AA.BB); }";
        let mut data_map = HashMap::new();
        let data_out = process_class_names(data_sheet, "hh", &mut data_map);
        assert!(
            data_out.contains("url(data:image/png;base64,AA.BB)"),
            "got: {data_out}"
        );
        let mut data_keys: Vec<_> = data_map.keys().map(|k| k.as_str()).collect();
        data_keys.sort_unstable();
        assert_eq!(data_keys, vec!["g"], "got {data_map:?}");

        // The ; terminator: a class nested in the SAME block after a custom
        // property must still hash (a terminator narrowed to } alone would
        // leave it unhashed).
        let nested = ".a { --x: 1px; .b { color: red } }";
        let mut nested_map = HashMap::new();
        let nested_out = process_class_names(nested, "hh", &mut nested_map);
        assert!(nested_out.contains(".b_hh"), "got: {nested_out}");
        assert_eq!(nested_map.keys().len(), 2, "got {nested_map:?}");

        // A block comment inside the value is still a comment: its ; and }
        // must not close the value (rv-tair-r1 delta finding).
        let commented_value = ".d { --x: red /* a;b */ more.f; }";
        let mut cv_map = HashMap::new();
        let cv_out = process_class_names(commented_value, "hh", &mut cv_map);
        assert!(cv_out.contains("more.f"), "got: {cv_out}");
        assert!(!cv_out.contains("f_hh"), "got: {cv_out}");
        assert_eq!(cv_map.keys().len(), 1, "got {cv_map:?}");

        // A string inside a custom property value is verbatim, including any
        // ; or . inside it.
        let strung = ".a { --x: \"a;b.c\"; }";
        let mut strung_map = HashMap::new();
        let strung_out = process_class_names(strung, "hh", &mut strung_map);
        assert!(strung_out.contains("\"a;b.c\""), "got: {strung_out}");
        let strung_keys: Vec<_> = strung_map.keys().map(|k| k.as_str()).collect();
        assert_eq!(strung_keys, vec!["a"], "got map {strung_map:?}");
    }

    #[test]
    fn test_mid_compound_parent_selector_rewrites_both_sides() {
        // The rewriter's documented contract: any non-ident character
        // terminates a class candidate, so a mid-compound `&` splits
        // `.foo&.bar` into two independently hashed names. grass rejects the
        // shape itself, but the text-level contract is what used to guard
        // this form — keep it pinned now that the rewriter can break builds.
        let scss = ".foo&.bar { color: red; }";
        let mut class_map = HashMap::new();
        let hashed = process_class_names(scss, "hh", &mut class_map);
        assert!(class_map.contains_key("foo"), "got: {hashed}");
        assert!(class_map.contains_key("bar"), "got: {hashed}");
        assert!(
            hashed.contains(".foo_hh&.bar_hh"),
            "both sides of the mid-compound & must be hashed, got: {hashed}"
        );
    }

    #[test]
    fn test_rewrite_broke_message_points_at_no_hash() {
        let msg = rewrite_broke_message("Error: expected selector");
        assert!(msg.contains("no_hash"), "got: {msg}");
        assert!(msg.contains("expected selector"), "got: {msg}");
    }

    #[test]
    fn test_no_hash_file_failure_names_the_real_file() {
        // The no_hash branch compiles through from_path, so its failure
        // diagnostic must keep naming the real file (dropping the no_hash
        // guard would degrade it to the synthetic ./stdin name).
        let dir = std::env::temp_dir().join(format!("tairitsu-scss-nh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.scss");
        std::fs::write(&bad, ".a { color: $nope; }").unwrap();
        let tokens = expand_file_scss(bad.to_string_lossy().as_ref(), None, true).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("bad.scss"), "got: {tokens}");
        // The no_hash branch reports grass's own diagnostic for the real
        // file -- pin its content, not just the compile_error marker.
        assert!(tokens.contains("nope"), "got: {tokens}");
    }

    #[test]
    fn test_inline_expansion_failure_is_a_compile_error() {
        // Pins the inline call site itself (expand_inline_scss), not just the
        // internals: reverting the call site to the old comment channel must
        // turn this red (the internals-only tests stay green in that case).
        let tokens = expand_inline_scss(".a { color: $nope; }", None, false).to_string();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("inline SCSS"), "got: {tokens}");
        assert!(!tokens.contains("CSS generation failed"), "got: {tokens}");
    }

    #[test]
    fn test_file_expansion_failure_is_a_compile_error() {
        // Pins the file call site: a broken sheet reached through file: must
        // hard-fail with the real path in the message.
        let dir = std::env::temp_dir().join(format!("tairitsu-scss-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.scss");
        std::fs::write(&bad, ".a { color: $nope; }").unwrap();
        let tokens = expand_file_scss(bad.to_string_lossy().as_ref(), None, false).to_string();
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
        let dir = std::env::temp_dir().join(format!("tairitsu-scss-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ok = dir.join("ok.scss");
        std::fs::write(&ok, ".a { color: red; }").unwrap();
        let tokens = expand_file_scss(ok.to_string_lossy().as_ref(), None, true).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("include_str"), "got: {tokens}");
        assert!(tokens.contains("ok.scss"), "got: {tokens}");
    }

    #[test]
    fn test_bare_string_literal_ending_in_scss_is_a_file_path() {
        // The packager's stylesheet extractor has always read the bare-literal
        // form as a file path; the parser used to dispatch it as inline content
        // because the path contains a dot.
        let input: ScssInput = syn::parse_str("\"styles/main.scss\"").unwrap();
        assert!(
            matches!(input.source, ScssSource::File(_)),
            "got {:?}",
            input.source
        );
        let input: ScssInput = syn::parse_str("\".a { color: red }\"").unwrap();
        assert!(
            matches!(input.source, ScssSource::Inline(_)),
            "got {:?}",
            input.source
        );
    }

    #[test]
    fn test_compile_failure_is_a_hard_error() {
        // Regression: a grass failure used to emit
        // `/* CSS generation failed: ... */` as the CSS and compile green —
        // shipping unstyled builds. It must now be a hard error carrying the
        // grass diagnostic.
        let result = compile_scss_with_hashing(".button { color: $no_such_var; }", None, false);
        let err = result.expect_err("broken SCSS must fail compilation");
        assert!(err.contains("no_such_var"), "got: {err}");
        // The diagnostic must quote the author's source, not the class-hashed
        // rewrite (columns shift by the hash suffix otherwise).
        assert!(
            err.contains(".button { color: $no_such_var; }"),
            "got: {err}"
        );

        // The token-level failure path emits a real compile_error! naming the
        // origin, never a CSS comment.
        let tokens = scss_error("inline SCSS", &err).to_string();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("inline SCSS"), "got: {tokens}");
        // The assembled message must carry grass's diagnostic, not just the
        // origin prefix.
        assert!(tokens.contains("no_such_var"), "got: {tokens}");
        assert!(!tokens.contains("CSS generation failed"), "got: {tokens}");
    }

    #[test]
    fn test_compile_basic_scss() {
        let scss = r#"
            .button {
                background: blue;
                color: white;
            }
        "#;

        let (css, class_map) = compile_ok(scss, None, false);

        assert!(css.contains("background:"));
        assert!(!class_map.is_empty());
    }

    #[test]
    fn test_nested_scss() {
        let scss = r#"
            .container {
                width: 100%;

                .item {
                    padding: 8px;
                }
            }
        "#;

        let (css, class_map) = compile_ok(scss, None, false);

        assert!(css.contains("width:"));
        assert!(class_map.contains_key("container"));
    }

    #[test]
    fn test_scope_isolation() {
        let scss = r#"
            .button {
                color: red;
            }
        "#;

        let (_css1, map1) = compile_ok(scss, Some("component1"), false);
        let (_css2, map2) = compile_ok(scss, Some("component2"), false);

        assert_ne!(map1.get("button").unwrap(), map2.get("button").unwrap());
    }

    #[test]
    fn test_url_with_dots() {
        let scss = r#"
            .card {
                background-image: url(http://example.com/image.png);
            }
        "#;

        let (css, class_map) = compile_ok(scss, None, false);

        assert!(css.contains("url("));
        assert!(class_map.contains_key("card"));
        assert!(!class_map.contains_key("png"));
    }

    #[test]
    fn test_chained_selectors() {
        let scss = r#"
            .foo.bar {
                color: red;
            }
        "#;

        let (css, class_map) = compile_ok(scss, None, false);

        assert!(class_map.contains_key("foo"));
        assert!(class_map.contains_key("bar"));
        let foo_hashed = class_map.get("foo").unwrap();
        let bar_hashed = class_map.get("bar").unwrap();
        assert!(css.contains(foo_hashed));
        assert!(css.contains(bar_hashed));
    }

    #[test]
    fn test_no_hash_passes_source_through_verbatim() {
        let scss = r"
            $code-bg: #131e32;
            .button { background: rgba(122, 162, 247, 0.08); }
        ";

        let (css, class_map) = compile_ok(scss, None, true);

        assert!(class_map.is_empty());
        assert!(css.contains(".button"), "class kept verbatim, got: {css}");
        assert!(css.contains("0.08"), "decimal kept verbatim, got: {css}");
    }

    #[test]
    fn test_hashed_output_keeps_leading_dot() {
        let scss = ".button { color: red; }";
        let (css, class_map) = compile_ok(scss, None, false);

        let hashed = class_map.get("button").unwrap();
        assert!(
            css.contains(&format!(".{hashed}")),
            "selector must keep its dot, got: {css}"
        );
    }

    #[test]
    fn test_decimal_literals_are_not_hashed() {
        // Regression: `0.08` used to be read as class `08);` etc., corrupting
        // the SCSS so grass failed with `expected "{"` on the *next* line.
        let scss = r"
            $accent-bg: rgba(122, 162, 247, 0.08);
            $code-bg: #131e32;
            .card { background: $accent-bg; box-shadow: 0 2px 12px rgba(0, 0, 0, .06); opacity: 0.5; }
        ";

        let (css, class_map) = compile_ok(scss, None, false);

        assert!(css.contains("0.08"), "got: {css}");
        assert!(css.contains(".06"), "got: {css}");
        assert!(css.contains("0.5"), "got: {css}");
        assert_eq!(
            class_map.keys().collect::<Vec<_>>(),
            vec![&"card".to_string()]
        );
    }

    #[test]
    fn test_comments_strings_and_interpolation_are_verbatim() {
        let scss = r"
            // .from-line-comment
            /* .from-block-comment */
            $bg: #0b1220;
            :root { --bg: #{$bg}; }
            .card { content: '.from-string'; }
        ";

        let (_css, class_map) = compile_ok(scss, None, false);

        assert!(class_map.contains_key("card"));
        assert!(!class_map.contains_key("from-line-comment"));
        assert!(!class_map.contains_key("from-block-comment"));
        assert!(!class_map.contains_key("from-string"));
        assert!(!class_map.contains_key("bg"), "interpolation left alone");
    }

    #[test]
    fn test_sass_builtin_dot_calls_are_not_hashed() {
        let scss = r"
            @use 'sass:map';
            $theme: (fg: black);
            .card { color: map.get($theme, fg); }
        ";

        let (_css, class_map) = compile_ok(scss, None, false);

        assert!(class_map.contains_key("card"));
        assert!(
            !class_map.contains_key("get"),
            "map.get() is a call, not a class"
        );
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
    fn test_use_resolves_against_load_paths() {
        let dir = std::env::temp_dir().join(format!("tairitsu-scss-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("_vars.scss"), "$c: #131e32;").unwrap();

        let scss = "@use 'vars' as v; .card { background: v.$c; }";
        let (css, _map) = compile_scss_inner(scss, None, true, std::slice::from_ref(&dir), None)
            .expect("fixture compiles");

        std::fs::remove_dir_all(&dir).ok();
        assert!(css.contains("#131e32"), "got: {css}");
    }

    #[test]
    fn test_file_source_resolves_relative_use_with_extension() {
        // Regression: hikari components write
        // `@use '../../../../theme/styles/variables.scss' as vars;` — an
        // explicit `.scss` extension, which grass's load-path fallback never
        // consults; only from_path gives it a real base directory.
        let dir = std::env::temp_dir().join(format!("tairitsu-scss-use-{}", std::process::id()));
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

        let content = std::fs::read_to_string(&main).unwrap();
        let load_paths = vec![comp.clone(), dir.clone()];
        let (css, _map) = compile_scss_inner(&content, None, true, &load_paths, Some(&main))
            .expect("fixture compiles");

        std::fs::remove_dir_all(&dir).ok();
        assert!(css.contains("#131e32"), "got: {css}");
    }

    #[test]
    fn test_parent_selector_and_pseudo_classes_survive() {
        // NOTE: valid SCSS only - the old fail-silent behaviour let this
        // fixture carry inputs grass rejects (& mid-compound, undefined
        // variables) and still pass on the pre-compile class map.
        let scss =
            ".foo:hover { color: red; } .ctx { &.active { color: blue; } } :not(.baz) { opacity: 1; }";
        let (css, class_map) = compile_ok(scss, None, false);

        for name in ["foo", "ctx", "active", "baz"] {
            let hashed = class_map
                .get(name)
                .unwrap_or_else(|| panic!("{name} hashed"));
            assert!(css.contains(&format!(".{hashed}")), "got: {css}");
        }
        assert!(css.contains(":hover"), "got: {css}");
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
