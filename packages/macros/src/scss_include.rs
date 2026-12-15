//! `include_scss!` -- compile a SCSS file with grass and generate a
//! type-safe enum of the class names that actually ship in the compiled
//! CSS.
//!
//! Unlike [`scss!`][crate::scss] -- which hands the caller the CSS -- this
//! macro is the consumer side of a stylesheet: pair it with
//! `scss! { file: ... }` over the same sheet and every `as_str()` name in
//! the generated enum is a class the compiled CSS really carries (both
//! macros run the same compiler over the same file with the same load
//! paths, and both emit class names verbatim).
//!
//! Extraction runs on the COMPILED CSS, not on the SCSS source: nesting is
//! already resolved, interpolation already expanded, and names that only
//! lived in comments or unrendered branches cannot leak into the enum.
//! Compilation failure is a hard compile error at the call site (same
//! behaviour as `scss!`), naming the file and carrying grass's
//! diagnostic.
//!
//! Known limits: extraction reflects selector vocabulary as it appears in
//! the compiled sheet. A dot-like token inside a custom property value
//! (`--x: a.b`) would surface as an extra variant -- a harmless superset,
//! never a missing name.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro::TokenStream;
use quote::{format_ident, quote};
use syn::{
    parse::{Parse, ParseStream},
    LitStr,
};

// --- Input syntax -----------------------------------------------------

struct IncludeScssInput {
    path: LitStr,
    prefix: Option<String>,
    enum_name: Option<syn::Ident>,
    filter: Option<String>,
}

impl Parse for IncludeScssInput {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let path: LitStr = input.parse()?;

        let mut prefix = None;
        let mut enum_name = None;
        let mut filter = None;

        while !input.is_empty() {
            input.parse::<syn::Token![,]>()?;
            if input.is_empty() {
                break;
            }

            let key: syn::Ident = input.parse()?;
            input.parse::<syn::Token![:]>()?;

            match key.to_string().as_str() {
                "prefix" => {
                    let v: LitStr = input.parse()?;
                    prefix = Some(v.value());
                }
                "enum_name" | "enum" => {
                    let id: syn::Ident = input.parse()?;
                    enum_name = Some(id);
                }
                "filter" => {
                    let v: LitStr = input.parse()?;
                    filter = Some(v.value());
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown option `{other}`, expected `prefix`, `enum_name` or `filter"
                        ),
                    ));
                }
            }
        }

        Ok(IncludeScssInput {
            path,
            prefix,
            enum_name,
            filter,
        })
    }
}

// --- Public entry point -----------------------------------------------

pub fn expand_include_scss(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as IncludeScssInput);
    expand_from_parts(
        &input.path.value(),
        input.prefix.as_deref(),
        input.enum_name.as_ref(),
        input.filter.as_deref(),
    )
    .into()
}

/// The whole expansion, split out so tests can drive it without the
/// proc-macro token API (which is unavailable outside macro expansion).
fn expand_from_parts(
    path_value: &str,
    prefix: Option<&str>,
    enum_name: Option<&syn::Ident>,
    filter: Option<&str>,
) -> proc_macro2::TokenStream {
    let crate_root = match std::env::var("CARGO_MANIFEST_DIR") {
        Ok(v) => v,
        Err(_) => {
            return quote! { ::core::compile_error!("CARGO_MANIFEST_DIR not set") };
        }
    };

    let full_path = std::path::Path::new(&crate_root).join(path_value);

    // Same load-path discipline as scss!'s file form: the sheet's own
    // directory, the crate root, then the theme styles discovery walk.
    let load_paths = crate::scss::file_load_paths(&full_path, &crate_root);
    let options = grass::Options::default().load_paths(&load_paths);

    let css = match grass::from_path(&full_path, &options) {
        Ok(css) => css,
        Err(e) => {
            let msg = format!(
                "include_scss!: SCSS compilation failed for file {:?}:\n{}",
                path_value, e
            );
            return quote! { ::core::compile_error!(#msg) };
        }
    };

    let mut classes = extract_classes_from_css(&css);

    if let Some(prefix_filter) = filter {
        let pf = prefix_filter.to_lowercase();
        classes.retain(|c| c.to_lowercase().starts_with(&pf));
    }

    if classes.is_empty() {
        let msg = format!(
            "include_scss!: '{}' compiled successfully but carries no CSS class selectors",
            path_value
        );
        return quote! { ::core::compile_error!(#msg) };
    }

    let output = generate_enum(&classes, path_value, prefix, enum_name);

    // Same dep-tracking discipline as scss!: the entry AND every sibling
    // `.scss` partial go through include_str!, because tracking the entry
    // alone let a partial-only edit keep stale classes (measured).
    let tracked = crate::scss::tracked_sheet_files(&full_path);
    let tracked_literals: Vec<proc_macro2::Literal> = tracked
        .iter()
        .map(|p| proc_macro2::Literal::string(p))
        .collect();
    quote! {
        const _: &[&'static str] = &[#(include_str!(#tracked_literals)),*];
        #output
    }
}

// --- Class extraction over compiled CSS --------------------------------

/// Every class selector the compiled CSS carries. Scans the FLAT output:
/// grass has already resolved nesting and interpolation, so what is left
/// is what ships. Strings, comments and url(...) payloads are skipped; a
/// dot must be followed by a name start (alphabetic, underscore, hyphen or
/// any non-ASCII byte) so decimals like `.5rem` never register. A dot-like
/// token inside a custom property value would surface as an extra variant
/// -- a documented superset, never a missing name.
fn extract_classes_from_css(css: &str) -> BTreeSet<String> {
    let bytes = css.as_bytes();
    let n = bytes.len();
    let mut classes = BTreeSet::new();
    let mut i = 0usize;
    while i < n {
        let c = bytes[i];
        if c == 47 && i + 1 < n && bytes[i + 1] == 42 {
            // block comment: skip to */
            i += 2;
            while i + 1 < n && !(bytes[i] == 42 && bytes[i + 1] == 47) {
                i += 1;
            }
            i = (i + 2).min(n);
        } else if c == 34 || c == 39 {
            // quoted literal (34 double, 39 single): skip with escapes
            // (92 = backslash)
            let quote = c;
            i += 1;
            while i < n {
                if bytes[i] == 92 && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else if (c == 117 || c == 85)
            && i + 4 <= n
            && (bytes[i + 1] == 114 || bytes[i + 1] == 82)
            && (bytes[i + 2] == 108 || bytes[i + 2] == 76)
            && bytes[i + 3] == 40
        {
            // url( token: the contained dots are data (extensions, hosts),
            // not class selectors. Consume through the matching ) -- quoted
            // forms inside are honoured (numbers are byte literals: 41 = ),
            // 34 = ", 39 = ', 92 = backslash).
            i += 4;
            while i < n {
                if bytes[i] == 92 && i + 1 < n {
                    i += 2;
                    continue;
                }
                if bytes[i] == 34 || bytes[i] == 39 {
                    let quote = bytes[i];
                    i += 1;
                    while i < n {
                        if bytes[i] == 92 && i + 1 < n {
                            i += 2;
                            continue;
                        }
                        if bytes[i] == quote {
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                if bytes[i] == 41 {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else if c == 46
            && i + 1 < n
            && (bytes[i + 1].is_ascii_alphabetic()
                || bytes[i + 1] == 95
                || bytes[i + 1] == 45
                || bytes[i + 1] >= 128)
        {
            // 46 = '.', 45 = '-': a name may start with a letter, underscore,
            // hyphen, or any non-ASCII byte (UTF-8 lead and continuation
            // bytes are all >= 0x80, so byte-level checks need no decoding).
            let start = i + 1;
            i = start;
            while i < n
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'-'
                    || bytes[i] == b'_'
                    || bytes[i] >= 128)
            {
                i += 1;
            }
            classes.insert(css[start..i].to_string());
        } else {
            i += 1;
        }
    }
    classes
}

/// First 8 hex chars of the SHA-256 of `class` -- a short, deterministic
/// discriminator for variant-id collisions.
fn class_hash(class: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(class.as_bytes()))
        .chars()
        .take(8)
        .collect()
}

/// Build a Rust identifier from a CSS class name without ever panicking:
/// non-representable characters fold to underscores and a digit-leading name
/// gets an underscore prefix. CSS allows any code point >= U+0080 in an
/// identifier, so Unicode names pass through parse_str unchanged; truly
/// unrepresentable names (emoji, punctuation) fall back to
/// `Class_<sha256-8>` rather than panicking the proc macro (rv-tair-r1
/// S2-1: format_ident! panics on non-XID_Start class names). The hash
/// keeps two distinct unrepresentable names from folding into one variant.
fn safe_ident(name: &str) -> syn::Ident {
    let sanitized: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let candidate = if sanitized.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{}", sanitized)
    } else {
        sanitized
    };
    syn::parse_str::<syn::Ident>(&candidate)
        .unwrap_or_else(|_| format_ident!("Class_{}", class_hash(name)))
}

//
// Known folding semantics: emoji/punctuation class names collapse to a
// deterministic Class_<sha256-8> variant (never panicking, never silently
// merging with a real class unless the sheet already had Class_<hash>);
// Unicode letters survive as real variants.
// --- Code generation --------------------------------------------------

fn generate_enum(
    classes: &BTreeSet<String>,
    file_path: &str,
    prefix_override: Option<&str>,
    enum_name_override: Option<&syn::Ident>,
) -> proc_macro2::TokenStream {
    let enum_name = match enum_name_override {
        Some(id) => id.clone(),
        None => derive_enum_name(file_path),
    };

    let mut variant_map: BTreeMap<syn::Ident, (String, &str)> = BTreeMap::new();

    for class in classes.iter() {
        let mut v = class_to_variant(class, prefix_override);
        let doc = format!("CSS class `.{}`", class);
        // Distinct class names can fold to one variant (`fab__item` and
        // `fab--item` both capitalise to FabItem; rv-b3b measured the same
        // on HkModal). Silently dropping the second hid a real class from
        // COUNT/ALL, so a collision suffixes the ident with a deterministic
        // hash of its own class name: every class keeps a variant,
        // `as_str` stays exact, and the set stays complete.
        if variant_map.contains_key(&v) {
            v = format_ident!("{}{}", v, class_hash(class));
            let mut n = 1;
            while variant_map.contains_key(&v) {
                v = format_ident!("{}{}{}", v, class_hash(class), n.to_string());
                n += 1;
            }
        }
        variant_map.insert(v, (doc, class.as_str()));
    }

    let variant_tokens: Vec<proc_macro2::TokenStream> = variant_map
        .iter()
        .map(|(v, (doc, _))| {
            quote! { #[doc = #doc] #v }
        })
        .collect();

    let match_arms: Vec<proc_macro2::TokenStream> = variant_map
        .iter()
        .map(|(v, (_, s))| {
            quote! { Self::#v => #s }
        })
        .collect();

    // Every variant in the generator's BTreeMap order (variant name). The
    // class-name set is what consumers compare, so the order is a stable
    // reproducibility detail rather than a semantic claim.
    let all_variants: Vec<proc_macro2::TokenStream> =
        variant_map.keys().map(|v| quote! { Self::#v }).collect();

    let count = variant_map.len();

    quote! {
        /// Auto-generated enum of CSS classes extracted from the compiled
        /// stylesheet.
        ///
        /// Each variant maps 1:1 to a class the compiled CSS carries.
        /// Use in rsx! `class:` attributes for compile-time safety.
        ///
        /// ```ignore
        /// // Single class via .as_str():
        /// let one = MySheet::MyClass.as_str();
        /// // Multiple classes via .class_names():
        /// let many = MySheet::class_names(&[MySheet::MyClass, MySheet::Other]);
        /// // The whole sheet: .ALL (slice) and .COUNT (usize).
        /// assert_eq!(MySheet::ALL.len(), MySheet::COUNT);
        /// ```
        ///
        /// This block is `ignore`d on purpose: cargo's doc lanes (`cargo doc`,
        /// `cargo test --doc`) cover lib and bin targets only, and every
        /// `include_scss!` site in the workspace today lives in a test target
        /// -- a doctest here would never be collected, so it would only look
        /// like a pin. The methods the example names are pinned where they are
        /// called instead: `as_str` / `ALL` / `COUNT` by hikari's enum-rollout
        /// guards and tairitsu's `include_scss_all.rs`, `class_names` by
        /// tairitsu's `include_scss_facade.rs`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum #enum_name {
            #(#variant_tokens),*
        }

        impl #enum_name {
            /// Returns the CSS class name string for this variant.
            pub const fn as_str(&self) -> &'static str {
                match self {
                    #(#match_arms),*
                }
            }

            /// Combine multiple class variants into a space-separated string
            /// suitable for constructing `tairitsu_vdom::Classes`.
            pub fn class_names(items: &[Self]) -> String {
                let mut s = String::new();
                for (i, item) in items.iter().enumerate() {
                    if i > 0 { s.push(' '); }
                    s.push_str(item.as_str());
                }
                s
            }

            /// Total number of known classes from this SCSS source.
            pub const COUNT: usize = #count;

            /// Every variant, exactly once, in a DETERMINISTIC order —
            /// currently sorted by variant name (the generator's BTreeMap).
            /// The order is a reproducibility detail, not a semantic claim:
            /// consumers compare the class SET (a correspondence guard
            /// matching shipped classes against emitted ones). If the
            /// generator's sort ever changes IN A WAY VISIBLE ON THIS
            /// FIXTURE, the pinned order reds; an equivalent re-sort (e.g.
            /// variant-name order vs class-name order, which this fixture
            /// cannot tell apart) would stay green -- update this doc
            /// manually alongside such a change.
            pub const ALL: &'static [Self] = &[#(#all_variants),*];
        }
    }
}

// --- Name helpers -----------------------------------------------------

fn derive_enum_name(path: &str) -> syn::Ident {
    let stem = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown");

    let pascal = to_pascal_case(stem);
    format_ident!("{}Classes", pascal)
}

fn class_to_variant(class: &str, prefix_override: Option<&str>) -> syn::Ident {
    let normalized = class
        .replace("--", "__")
        .replace('-', "_")
        .replace("__", "_");

    let parts: Vec<&str> = normalized.split('_').filter(|p| !p.is_empty()).collect();

    if parts.is_empty() {
        return format_ident!("Unknown");
    }

    let candidate = match prefix_override {
        Some(prefix) => {
            let rest: String = if parts.len() > 1 {
                parts[1..].iter().map(|p| capitalize(p)).collect()
            } else {
                String::new()
            };
            capitalize(prefix) + &rest
        }
        None => parts.iter().map(|p| capitalize(p)).collect(),
    };
    safe_ident(&candidate)
}

fn to_pascal_case(s: &str) -> String {
    s.split(['-', '_', '.'])
        .filter(|p| !p.is_empty())
        .map(capitalize)
        .collect()
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(abs_path: &str) -> proc_macro2::TokenStream {
        expand_from_parts(abs_path, None, None, None)
    }

    fn write_sheet(dir: &std::path::Path, name: &str, body: &str) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p.to_string_lossy().to_string()
    }

    #[test]
    fn test_compiles_sheet_and_extracts_shipped_classes() {
        let dir = std::env::temp_dir().join(format!("tairitsu-inc-ok-{}", std::process::id()));
        let path = write_sheet(
            &dir,
            "widget.scss",
            ".btn { color: red; } .btn:hover { color: blue; } @media screen { .resp { color: green; } } .wrap { .inner { color: red; } } .card { content: '.ghost'; --x: a.b; background: url(icon.png); width: 0.5rem; } /* .loud { color: red } */ .Btn-Accent { color: white; } .-dash { color: white; } .按钮 { color: white; } . { color: red; } $unused-later: 1; .keep { color: red; } // .commented { color: red }"
        );
        let tokens = expand(&path).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("pub enum WidgetClasses"), "got: {tokens}");
        // selectors from plain rules, media queries, nesting and later
        // declarations all survive
        for class in [
            "btn",
            "resp",
            "inner",
            "wrap",
            "card",
            "keep",
            "Btn-Accent",
            "-dash",
            "按钮",
        ] {
            assert!(tokens.contains(class), "missing {class}, got: {tokens}");
        }
        // names that only lived in a string or a comment must not become
        // variants (custom property values are a documented superset and MAY
        // add variants)
        assert!(!tokens.contains("ghost"), "got: {tokens}");
        assert!(!tokens.contains("commented"), "got: {tokens}");
        // dep tracking routes the sheet through include_str!
        assert!(tokens.contains("include_str"), "got: {tokens}");
        // Call-site coverage (rv205c S3-b): the ENUM side must track its
        // siblings too -- reverting only this call site back to entry-only
        // left the enum able to ship stale classes while every other test
        // stayed green.
        let dir2 = std::env::temp_dir().join(format!("tairitsu-inc-track-{}", std::process::id()));
        std::fs::create_dir_all(&dir2).unwrap();
        std::fs::write(dir2.join("_sibling.scss"), ".sib { color: red; }").unwrap();
        let sheet2 = dir2.join("entry.scss");
        std::fs::write(&sheet2, "@use 'sibling'; .own { color: blue; }").unwrap();
        let tracked_tokens = expand(sheet2.to_str().expect("utf-8 temp")).to_string();
        std::fs::remove_dir_all(&dir2).ok();
        assert!(
            tracked_tokens.contains("_sibling.scss"),
            "the enum side must track sibling partials too, got: {tracked_tokens}"
        );
        // url( payloads are data: extensions never become variants
        assert!(!tokens.contains("png"), "got: {tokens}");
        // emoji/punctuation fold deterministically (Class_<sha256-8>),
        // never panicking the proc macro (rv-tair-r1 S2-1 / S3-1)
        assert!(
            tokens.contains("Class_"),
            "emoji fallback variant missing, got: {tokens}"
        );
        // digit-leading names fold via safe_ident's underscore prefix; that
        // contract is pinned at the unit level below (a .5col fixture would
        // be invalid CSS and grass rejects the whole sheet).
        // decimals and loud-comment content never become variants
        assert!(!tokens.contains("rem"), "got: {tokens}");
        assert!(!tokens.contains("loud"), "got: {tokens}");
    }

    // MUT: fold-collision-drop -- reverting the collision branch to entry().or_insert() reds this test (COUNT 2->1).
    // Swapping which class owns the bare name reds the ownership assertion below.
    #[test]
    fn test_folding_collision_keeps_every_class() {
        // rv-b3b / hikari HkModal: `fab__item` and `fab--item` capitalise
        // to the same variant, and both are real classes -- the second
        // must get a deterministic suffix, not vanish.
        let dir = std::env::temp_dir().join(format!("tairitsu-fold-{}", std::process::id()));
        let path = write_sheet(
            &dir,
            "fold.scss",
            ".fab__item { color: red; } .fab--item { color: blue; }",
        );
        let tokens = expand(&path).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(
            tokens.contains("FabItem"),
            "base variant must survive, got: {tokens}"
        );
        assert!(
            tokens.contains("COUNT : usize = 2usize"),
            "both classes must survive as variants (COUNT == 2), got: {tokens}"
        );
        // Ownership pin (rv205c S2-3): the bare `FabItem` variant must keep
        // mapping to the class that owned it before the fix -- 0.6.4
        // consumers read `FabItem.as_str()`, so handing the bare name to the
        // other class would silently flip a published mapping. A BTreeSet
        // visits `-` (0x2D) before `_` (0x5F), so `fab--item` owns the base.
        assert!(
            tokens.contains("Self :: FabItem => \"fab--item\""),
            "bare variant must still map to fab--item, got: {tokens}"
        );
        assert!(
            tokens.contains("\"fab__item\""),
            "the collided class must stay reachable, got: {tokens}"
        );
        assert!(tokens.contains("\"fab__item\""), "got: {tokens}");
        assert!(tokens.contains("\"fab--item\""), "got: {tokens}");
    }

    #[test]
    fn test_collision_suffix_is_deterministic_and_unique() {
        // rv205a/rv205c M2-M4: the suffix must be a function of the class
        // NAME (so it survives unrelated sheet edits and is stable across
        // builds), not a position counter or a constant.
        assert_eq!(class_hash("fab__item"), class_hash("fab__item"));
        assert_ne!(
            class_hash("fab__item"),
            class_hash("fab--item"),
            "distinct classes need distinct discriminators"
        );
        // Shape: 8 lowercase hex chars.
        let h = class_hash("fab__item");
        assert_eq!(h.len(), 8, "got: {h}");
        assert!(h
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn test_expansion_is_byte_identical_across_runs() {
        // End-to-end determinism (rv205a M2b): a suffix built from a
        // timestamp or a process id at the CALL SITE would pass a direct
        // class_hash test but produce a different enum every build, which
        // silently rewrites `as_str` mappings downstream. Expanding the
        // same sheet twice must therefore yield byte-identical tokens.
        let dir = std::env::temp_dir().join(format!("tairitsu-det-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = dir.join("det.scss");
        std::fs::write(
            &sheet,
            ".fab--item { color: red; } .fab__item { color: blue; }",
        )
        .unwrap();
        let first = expand(sheet.to_str().expect("utf-8 temp")).to_string();
        let second = expand(sheet.to_str().expect("utf-8 temp")).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(first, second, "two expansions of one sheet diverged");
        assert!(
            first.contains("FabItem87cbd8e0"),
            "the collided class keeps its deterministic suffix, got: {first}"
        );
    }

    #[test]
    fn test_collision_chain_keeps_every_class() {
        // rv205a probe: a class name that already looks like a suffixed
        // variant collides with the generated suffix, so the `while` loop
        // must add its own discriminator rather than overwrite.
        let dir = std::env::temp_dir().join(format!("tairitsu-chain-{}", std::process::id()));
        // The class that GETS the suffix is the one that arrives second:
        // BTreeSet visits `-` (0x2D) before `_` (0x5F), so `fab--item`
        // takes the bare name and `fab__item` is the collided one. Hashing
        // the wrong class made the collider unique and the chain untested
        // (rv205b: the `while` loop below was dead code with that fixture).
        let suffix = class_hash("fab__item");
        let collider = format!(".FabItem{}", suffix);
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = dir.join("chain.scss");
        std::fs::write(
            &sheet,
            format!(
                ".fab--item {{ color: red; }} .fab__item {{ color: blue; }} {} {{ color: green; }}",
                collider
            ),
        )
        .unwrap();
        let tokens = expand(sheet.to_str().expect("utf-8 temp")).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(
            tokens.contains("COUNT : usize = 3usize"),
            "all three classes must survive (the chain needs its own suffix), got: {tokens}"
        );
    }

    #[test]
    fn test_variant_names_survive_edge_class_names() {
        // rv-tair-r1 S2-1/S3-1: emoji/punctuation fold to a deterministic
        // Class_<sha256-8> variant instead of panicking; digit-leading
        // names get the underscore prefix.
        assert_eq!(class_to_variant("5col", None).to_string(), "_5col");
        assert_eq!(class_to_variant("-dash", None).to_string(), "Dash");
        assert_eq!(class_to_variant("-btn-x", None).to_string(), "BtnX");
    }

    #[test]
    fn test_broken_sheet_is_a_compile_error() {
        let dir = std::env::temp_dir().join(format!("tairitsu-inc-bad-{}", std::process::id()));
        let path = write_sheet(&dir, "broken.scss", ".btn { color: $nope; }");
        let tokens = expand(&path).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("compile_error"), "got: {tokens}");
        assert!(tokens.contains("SCSS compilation failed"), "got: {tokens}");
        assert!(tokens.contains("broken.scss"), "got: {tokens}");
    }

    #[test]
    fn test_filter_narrows_variants() {
        let dir = std::env::temp_dir().join(format!("tairitsu-inc-filter-{}", std::process::id()));
        let path = write_sheet(
            &dir,
            "filtered.scss",
            ".btn-primary { color: red; } .Btn-Accent { color: white; } .chip { color: blue; }",
        );
        let ident = quote::format_ident!("FilteredClasses");
        let tokens = expand_from_parts(&path, None, Some(&ident), Some("btn-")).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("BtnPrimary"), "got: {tokens}");
        // The filter is case-insensitive (to_lowercase on both sides): a
        // mixed-case class must match a lowercase filter, or the
        // normalisation could be silently removed (rv-tair-r2 S2-1).
        assert!(
            tokens.contains("BtnAccent"),
            "filter must be case-insensitive, got: {tokens}"
        );
        assert!(!tokens.contains("Chip"), "got: {tokens}");
    }

    #[test]
    fn test_prefix_and_enum_name_overrides() {
        let dir = std::env::temp_dir().join(format!("tairitsu-inc-pfx-{}", std::process::id()));
        let path = write_sheet(&dir, "named.scss", ".btn-primary { color: red; }");
        let ident = quote::format_ident!("MyEnum");
        let tokens = expand_from_parts(&path, Some("hi"), Some(&ident), None).to_string();
        std::fs::remove_dir_all(&dir).ok();
        assert!(tokens.contains("pub enum MyEnum"), "got: {tokens}");
        assert!(tokens.contains("HiPrimary"), "got: {tokens}");
    }
}
