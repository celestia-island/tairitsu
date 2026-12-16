use std::path::Path;

use indicatif::{ProgressBar, ProgressStyle};

/// Scaffold `<name>/` under the current directory: the `tairitsu new` /
/// `tairitsu init` path.
pub fn init_project(name: &str) -> crate::Result<()> {
    init_project_at(Path::new("."), name)
}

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
    // The bootstrap below follows the order the bootstrap-order gate owns
    // (`packages/bootstrap-order/src/gate.rs`, `STEPS`), and
    // `the_scaffold_bootstraps_in_the_documented_order` measures this text
    // with that gate.
    let lib_rs = r#"use tairitsu_macros::rsx;
use tairitsu_vdom::{runtime, Signal, VNode, VText};
use tairitsu_web::{init_runtime, WitPlatform};

fn App() -> VNode {
    let count = Signal::new(0);

    let count_display = count.clone();
    let increment = count.clone();
    let decrement = count.clone();

    rsx! {
        div {
            style: "font-family: sans-serif; max-width: 600px; margin: 4rem auto; text-align: center",
            h1 { "Hello, Tairitsu!" }
            p { "A full-stack framework powered by the WASM Component Model." }
            div {
                style: "margin-top: 2rem",
                button {
                    style: "font-size: 1.2rem; padding: 0.5rem 1rem; margin: 0 0.5rem; cursor: pointer",
                    onclick: move |_| {
                        let c = decrement.get();
                        decrement.set(c - 1);
                    },
                    "-"
                }
                span {
                    style: "font-size: 1.5rem; margin: 0 1rem",
                    ..txt(&count_display.get().to_string())
                }
                button {
                    style: "font-size: 1.2rem; padding: 0.5rem 1rem; margin: 0 0.5rem; cursor: pointer",
                    onclick: move |_| {
                        let c = increment.get();
                        increment.set(c + 1);
                    },
                    "+"
                }
            }
        }
    }
}

fn txt(text: &str) -> Vec<VNode> {
    vec![VNode::Text(VText::new(text))]
}

#[export_name = "tairitsu_component_bootstrap"]
pub extern "C" fn bootstrap() {
    // 1. Register the app's component BEFORE anything renders. Rendered first
    //    instead, the frame's signals belong to a throwaway component and
    //    every later `set` marks a component nothing renders: the update
    //    disappears, with no error.
    let component_id = runtime::use_component(App);

    // 2. Render the first frame inside that component, so its signals land in
    //    the app's slot space.
    let vnode = runtime::with_component(component_id, App);

    // 3. Mount it and wire the runtime. `mount_vnode_to_app` returns the
    //    rendered root element, and diff patches are relative to it: pass
    //    the SAME root to `init_runtime`, otherwise top-level patch indexes
    //    resolve against the mount parent and every update after the first
    //    is silently dropped.
    let platform = WitPlatform::new().expect("Failed to create WitPlatform");
    let root = platform
        .mount_vnode_to_app(vnode.clone())
        .expect("Failed to mount");
    init_runtime(root);

    // 4. Store the vnode that is on screen as the baseline the first update
    //    is diffed against.
    runtime::store_initial_vnode(component_id, vnode);
}
"#;
    std::fs::write(root.join("src").join("lib.rs"), lib_rs)?;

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
    use std::collections::BTreeSet;

    use super::*;
    use tairitsu_bootstrap_order::{gate::STEPS, order_of, render_sequence};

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

    /// The generated bootstrap runs the four documented steps, once each, in
    /// the order `packages/bootstrap-order` owns.
    ///
    /// MUT:scaffold-order-documented — the measurement is the gate's own
    /// `order_of`: a template reverted to the pre-#217 shape (render, then
    /// mount; none of the four steps) measures `(none)`, and a template with
    /// two steps swapped measures a different sequence. Either reds this.
    #[test]
    fn the_scaffold_bootstraps_in_the_documented_order() {
        let (_dir, lib, _) = scaffold();
        let (order, duplicates) = order_of(&lib).unwrap();
        assert!(duplicates.is_empty(), "a step ran twice: {duplicates:?}");
        assert_eq!(render_sequence(&order), render_sequence(&STEPS), "{lib}");
    }

    /// The control for the test above: the same measurement refuses both the
    /// pre-#217 bootstrap and an all-four-steps-but-tail-swapped bootstrap, so
    /// the equality there discriminates the order and not the presence of the
    /// step names.
    ///
    /// MUT:scaffold-order-negative-control — a fixture rebuilt in the
    /// documented order, or a measurement that returned one sequence for both
    /// shapes, reds the `(none)` equality or the `assert_ne!`; a presence-only
    /// check would keep the positive test green on the tail-swapped shape.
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
        let (order, _) = order_of(pre_217).unwrap();
        assert_eq!(render_sequence(&order), "(none)");

        // Every step present, the two tail steps exchanged.
        let tail_swapped = format!(
            "fn f() {{ runtime::{}(a); runtime::{}(a, b); mount(c); {}(d); runtime::{}(a, e); }}",
            STEPS[0], STEPS[1], STEPS[3], STEPS[2]
        );
        let (order, _) = order_of(&tail_swapped).unwrap();
        assert_eq!(order.len(), STEPS.len(), "{tail_swapped}");
        assert_ne!(order, STEPS, "{tail_swapped}");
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
