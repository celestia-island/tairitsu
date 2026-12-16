use std::path::Path;

use indicatif::{ProgressBar, ProgressStyle};

/// Scaffold `<name>/` under the current directory: the `tairitsu new` /
/// `tairitsu init` path.
pub fn init_project(name: &str) -> crate::Result<()> {
    init_project_at(Path::new("."), name)
}

/// The generated `src/lib.rs`, kept as a checked-in template resource instead
/// of an inline string: the tests compile and drive these exact bytes
/// (`include!` in `tests` below), so the scaffold cannot drift from the crates
/// it targets without a compile error.
const SCAFFOLD_LIB: &str = include_str!("../../res/scaffold/lib.rs");

/// Scaffold `<dir>/<name>/` with its manifest, `src/lib.rs` and `.gitignore`.
pub fn init_project_at(dir: &Path, name: &str) -> crate::Result<()> {
    let t = crate::i18n::translations();
    let pb = ProgressBar::new_spinner();
    pb.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.green} {msg}")
            .expect("invalid progress spinner template"),
    );

    let root = dir.join(name);
    let line = published_line();

    pb.set_message(t.cli.init_creating_dir.as_str());
    std::fs::create_dir_all(root.join("src"))?;

    pb.set_message(t.cli.init_writing_cargo.as_str());
    // Every crate the template imports is declared here
    // (`the_scaffold_declares_every_crate_its_template_imports`).
    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
tairitsu-web = {{ version = "{line}", features = ["wit-bindings"] }}
tairitsu-macros = "{line}"
tairitsu-hooks = "{line}"
tairitsu-vdom = "{line}"

[package.metadata.tairitsu]
app-name = "{name}"

[package.metadata.tairitsu.build]
target = "component"

[package.metadata.tairitsu.dev]
port = 3000

[profile.dev-wasm]
inherits = "release"
lto = true
opt-level = 'z'
codegen-units = 1
panic = "abort"
"#,
        name = name,
        line = line
    );
    std::fs::write(root.join("Cargo.toml"), cargo_toml)?;

    pb.set_message(t.cli.init_writing_lib.as_str());
    // The template's bootstrap follows the order the bootstrap-order gate owns
    // (`packages/bootstrap-order/src/gate.rs`, `STEPS`);
    // `the_scaffold_bootstraps_in_the_documented_order` measures its
    // `bootstrap()` body with that gate.
    std::fs::write(root.join("src").join("lib.rs"), SCAFFOLD_LIB)?;

    let gitignore = "/target
/dist
*.wasm
node_modules/
";
    std::fs::write(root.join(".gitignore"), gitignore)?;

    let msg = t.cli.init_project_created.replace("{name}", name);
    pb.finish_with_message(msg);

    crate::log_ok!("{}:", t.cli.init_next_steps);
    crate::log_info!("  cd {}", name);
    crate::log_info!("  tairitsu dev");

    Ok(())
}

/// The line the scaffold pins its `tairitsu-*` dependencies to: this crate's
/// own `major.minor`. The family shares one workspace version and ships in
/// lockstep, so a workspace bump moves the scaffold with it.
fn published_line() -> String {
    env!("CARGO_PKG_VERSION")
        .split('.')
        .take(2)
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use tairitsu_bootstrap_order::{fn_definitions, gate::STEPS, order_of, render_sequence};

    use super::*;

    // The scaffolded `src/lib.rs`, compiled into this test binary: the exact
    // bytes `init_project_at` writes are the code these tests drive.
    include!("../../res/scaffold/lib.rs");

    /// A freshly scaffolded project: the generated `src/lib.rs` and its parsed
    /// manifest (the temp dir is returned so it outlives the read).
    fn scaffold() -> (tempfile::TempDir, String, toml::Value) {
        let dir = tempfile::tempdir().unwrap();
        init_project_at(dir.path(), "demo").unwrap();
        let lib = std::fs::read_to_string(dir.path().join("demo/src/lib.rs")).unwrap();
        let manifest = std::fs::read_to_string(dir.path().join("demo/Cargo.toml")).unwrap();
        let manifest = toml::from_str(&manifest).unwrap();
        (dir, lib, manifest)
    }

    /// The `bootstrap()` body: the gate's `boot_app` rule measures the body of
    /// the one definition (`packages/bootstrap-order/src/gate.rs` takes
    /// `fn_definitions(&source, BOOT_FN).first().body`), never the whole file.
    fn bootstrap_body(source: &str) -> String {
        fn_definitions(source, "bootstrap")
            .expect("the bootstrap entry is readable")
            .first()
            .and_then(|definition| definition.body)
            .expect("the template defines fn bootstrap() with a body")
            .text(source)
            .to_string()
    }

    /// The text nodes of a vnode tree, in order.
    fn texts(vnode: &tairitsu_vdom::VNode) -> Vec<String> {
        match vnode {
            tairitsu_vdom::VNode::Text(text) => vec![text.text.clone()],
            tairitsu_vdom::VNode::Element(element) => {
                element.children.iter().flat_map(texts).collect()
            }
            tairitsu_vdom::VNode::Fragment(children) => children.iter().flat_map(texts).collect(),
            _ => Vec::new(),
        }
    }

    /// Every text an update wrote, including texts nested under `UpdateChild`
    /// (a patch batch addresses the root and nests the child-level edits).
    fn updated_texts(patches: &[tairitsu_vdom::Patch]) -> Vec<String> {
        let mut texts = Vec::new();
        for patch in patches {
            match patch {
                tairitsu_vdom::Patch::UpdateText { text } => texts.push(text.clone()),
                tairitsu_vdom::Patch::UpdateChild { patches, .. } => {
                    texts.extend(updated_texts(patches));
                }
                _ => {}
            }
        }
        texts
    }

    /// A click handler as the vdom stores it.
    type ClickHandler = Rc<RefCell<dyn FnMut(Box<dyn tairitsu_vdom::EventData>)>>;

    /// The click handler of the first element whose text is `label`.
    fn click_handler(vnode: &tairitsu_vdom::VNode, label: &str) -> Option<ClickHandler> {
        match vnode {
            tairitsu_vdom::VNode::Element(element) => {
                if texts(vnode).iter().any(|text| text == label) {
                    if let Some(handler) = element.event_handlers.get("click") {
                        return Some(Rc::clone(handler));
                    }
                }
                element
                    .children
                    .iter()
                    .find_map(|child| click_handler(child, label))
            }
            tairitsu_vdom::VNode::Fragment(children) => children
                .iter()
                .find_map(|child| click_handler(child, label)),
            _ => None,
        }
    }

    /// The generated bootstrap runs the four documented steps, once each, in
    /// the order `packages/bootstrap-order` owns: measured over the
    /// `bootstrap()` body, so a step moved out of the entry does not count.
    ///
    /// MUT:scaffold-order-documented — the measurement is the gate's own
    /// `order_of` over the entry body: a template reverted to the pre-#217
    /// shape (render, then mount; none of the four steps) measures `(none)`, a
    /// template with two steps swapped measures a different sequence, and the
    /// four steps moved into a helper `bootstrap()` never calls measure
    /// `(none)`. Any of them reds this.
    #[test]
    fn the_scaffold_bootstraps_in_the_documented_order() {
        let (_dir, lib, _) = scaffold();
        let body = bootstrap_body(&lib);
        let (order, duplicates) = order_of(&body).unwrap();
        assert!(duplicates.is_empty(), "a step ran twice: {duplicates:?}");
        assert_eq!(render_sequence(&order), render_sequence(&STEPS), "{body}");
    }

    /// The control for the test above: the same measurement refuses the
    /// pre-#217 bootstrap, an all-four-steps-but-tail-swapped bootstrap, and
    /// the four steps moved out of `bootstrap()` into a helper it never calls.
    /// So the equality there discriminates the order inside the entry body,
    /// not the presence of the step names somewhere in the file.
    ///
    /// MUT:scaffold-order-negative-control — a fixture rebuilt in the
    /// documented order, a measurement over the whole file instead of the
    /// entry body (the moved-out shape then reads `STEPS`), or one sequence
    /// for two shapes, reds the `(none)` equality or the `assert_ne!` here.
    #[test]
    fn the_broken_bootstrap_shapes_measure_as_a_different_order() {
        // The scaffold as it shipped before #235: render first, mount after.
        let pre_217 = r#"
            #[export_name = "tairitsu_component_bootstrap"]
            pub extern "C" fn bootstrap() {
                let platform = WitPlatform::new().expect("Failed to create WitPlatform");
                let app = App::builder().build();
                let _root = platform.mount_vnode_to_app(app).expect("Failed to mount");
            }
        "#;
        let (order, _) = order_of(&bootstrap_body(pre_217)).unwrap();
        assert_eq!(render_sequence(&order), "(none)");

        // Every step present, the two tail steps exchanged.
        let tail_swapped = format!(
            "fn bootstrap() {{ runtime::{}(a); runtime::{}(a, b); mount(c); {}(d); runtime::{}(a, e); }}",
            STEPS[0], STEPS[1], STEPS[3], STEPS[2]
        );
        let (order, _) = order_of(&bootstrap_body(&tail_swapped)).unwrap();
        assert_eq!(order.len(), STEPS.len(), "{tail_swapped}");
        assert_ne!(order, STEPS, "{tail_swapped}");

        // All four steps present, in a helper `bootstrap()` never calls.
        let moved_out = format!(
            "fn bootstrap() {{ let platform = WitPlatform::new(); }}\nfn helper() {{ runtime::{}(a); runtime::{}(a, b); {}(d); runtime::{}(a, e); }}",
            STEPS[0], STEPS[1], STEPS[2], STEPS[3]
        );
        let (order, _) = order_of(&bootstrap_body(&moved_out)).unwrap();
        assert_eq!(render_sequence(&order), "(none)");
    }

    /// The generated counter moves: the first frame's signal lives in the app
    /// component's hook slot and is handed back on the re-render, so the
    /// click's `set` marks the app dirty and lands the new text as a patch.
    ///
    /// MUT:scaffold-use-signal-hook-slot — reverting the template's
    /// `use_signal(|| 0i32)` to a plain `Signal::new(0)` rebuilds the signal at
    /// 0 on the re-render: the diff against the stored "0" is empty (no
    /// `UpdateText` patch, stored vnode still "0"), and the patch assertion
    /// reds.
    #[test]
    fn the_scaffold_counter_moves_after_a_click() {
        let component = tairitsu_vdom::runtime::use_component(App);
        let first = tairitsu_vdom::runtime::with_component(component, App);
        assert!(
            texts(&first).contains(&"0".to_string()),
            "the first frame shows the initial count: {first:?}"
        );
        tairitsu_vdom::runtime::store_initial_vnode(component, first.clone());

        let batches: Rc<RefCell<Vec<Vec<tairitsu_vdom::Patch>>>> =
            Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&batches);
        tairitsu_vdom::runtime::set_apply_patches_callback(move |_, patches| {
            sink.borrow_mut().push(patches)
        });

        let click = click_handler(&first, "+").expect("the first frame has the + click handler");
        let event = tairitsu_vdom::MouseEvent::default();
        click.borrow_mut()(Box::new(event));
        tairitsu_vdom::runtime::flush_render();

        let text_patches: Vec<String> = batches
            .borrow()
            .iter()
            .flat_map(|patches| updated_texts(patches))
            .collect();
        assert_eq!(
            text_patches,
            vec!["1".to_string()],
            "the click's set must reach the host as a text patch"
        );
        let now = tairitsu_vdom::runtime::get_current_vnode(component)
            .expect("the re-render stored the new vnode");
        assert!(
            texts(&now).contains(&"1".to_string()),
            "the stored vnode reads 1: {now:?}"
        );
    }

    /// Every crate the template imports is declared in the manifest, and the
    /// manifest declares nothing else from the family.
    ///
    /// MUT:scaffold-declares-imports — the pre-#235 manifest let the template
    /// `use tairitsu_vdom` without declaring it; dropping any `tairitsu-*`
    /// dependency the template still imports (or adding one it does not use)
    /// reds the set equality.
    #[test]
    fn the_scaffold_declares_every_crate_its_template_imports() {
        let (_dir, lib, manifest) = scaffold();
        let imported: BTreeSet<String> = lib
            .lines()
            .filter_map(|line| line.strip_prefix("use "))
            .filter_map(|path| path.split("::").next())
            .map(|root| root.replace('_', "-"))
            .collect();
        let declared: BTreeSet<String> = manifest
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .expect("the manifest has a [dependencies] table")
            .keys()
            .filter(|key| key.starts_with("tairitsu-"))
            .cloned()
            .collect();
        assert!(!imported.is_empty(), "no `use` line found in:\n{lib}");
        assert_eq!(imported, declared);
    }

    /// The `tairitsu-*` dependencies follow the family's current line.
    ///
    /// MUT:scaffold-version-line — the pre-#235 template pinned `"0.4"` while
    /// the family was on 0.6; replacing `published_line()` in the manifest
    /// with a stale literal reds the equality.
    #[test]
    fn the_scaffold_pins_the_family_version_line() {
        let (_dir, _, manifest) = scaffold();
        let expected: String = env!("CARGO_PKG_VERSION")
            .split('.')
            .take(2)
            .collect::<Vec<_>>()
            .join(".");
        let dependencies = manifest
            .get("dependencies")
            .and_then(toml::Value::as_table)
            .expect("the manifest has a [dependencies] table");
        let pinned: Vec<(&str, &str)> = dependencies
            .iter()
            .filter(|(key, _)| key.starts_with("tairitsu-"))
            .map(|(key, spec)| {
                let version = spec
                    .get("version")
                    .and_then(toml::Value::as_str)
                    .or_else(|| spec.as_str())
                    .unwrap_or_default();
                (key.as_str(), version)
            })
            .collect();
        assert!(
            !pinned.is_empty(),
            "no tairitsu-* dependency to check: {pinned:?}"
        );
        for (key, version) in pinned {
            assert_eq!(version, expected, "{key}");
        }
    }
}
