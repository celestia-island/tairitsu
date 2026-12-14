//! The minimal REAL tairitsu component behind `scripts/browser_e2e.py
//! --scenario real-component`.
//!
//! Every other browser scenario in that harness boots a hand-written JavaScript
//! wrapper — a stub shaped like a component. This crate is the opposite: a real
//! `wasm32-wasip2` guest whose WIT world and boot lifecycle come from
//! `tairitsu-web` (the `browser-full` world plus its `lifecycle.start` export),
//! built through the packager, so the scenario exercises the shipped path (jco
//! wrapper, wrapper loader, boot runtime, browser-glue) end to end.
//!
//! Two observable surfaces, both required by the scenario:
//!
//!   * `#real-title` / `#real-count` — the FIRST render, i.e. proof the boot
//!     entry ran and the guest wrote the DOM through the WIT platform;
//!   * `#real-increment` — clicking it sets a hook signal, which must re-render
//!     the component, diff against the stored vnode and patch `#real-count` in
//!     place. That is the update round-trip (state -> patch -> DOM) a stub
//!     cannot fake.
//!
//! Bootstrap order, and why it is that order:
//!
//!   1. register the component (`use_component`);
//!   2. render the first frame INSIDE it (`with_component`) — a hook signal is
//!     bound to the component that owns its hook slot, and a plain `Signal`
//!     read outside any component has no component to re-render;
//!   3. mount that frame and hand the SAME root to `init_runtime`;
//!   4. store the frame as the component's baseline vnode, so the next render
//!     diffs against what is actually in the DOM.
//!
//! Measured, not assumed: the first version of this fixture used the shape
//! `docs/en/guides/migration/dioxus-to-tairitsu.md` shows in its minimal example —
//! a plain `Signal` in an `App` struct, mounted as-is. That example never
//! registers a component at all (no `use_component`), so it is a third shape, not
//! the old order of this one. The scenario measured `#real-count` staying at 0
//! after a click; whether the handler ran or the re-render never happened is not
//! distinguishable from outside, and the fix (hook signal + render inside the
//! component) is what this file does.

use tairitsu_hooks::use_signal;
use tairitsu_macros::rsx;
use tairitsu_vdom::{VNode, VText};
use tairitsu_web::WitPlatform;

/// The whole app. `use_signal` keeps the counter in a hook slot owned by the
/// component, so `set` marks THAT component dirty instead of silently writing
/// a value nothing listens to.
fn app() -> VNode {
    let count = use_signal(|| 0i32);
    let shown = count.get();
    let bump = count.clone();

    rsx! {
        div { id: "real-component", class: "real-component",
            h1 { id: "real-title", "Tairitsu real component" }
            p { "A real wasm32-wasip2 guest rendered through the WIT platform." }
            div { class: "counter",
                span { id: "real-count", ..txt(&shown.to_string()) }
                button {
                    id: "real-increment",
                    onclick: move |_| {
                        let next = bump.get() + 1;
                        bump.set(next);
                    },
                    "Increment"
                }
            }
        }
    }
}

fn txt(text: &str) -> Vec<VNode> {
    vec![VNode::Text(VText {
        text: text.to_string(),
    })]
}

/// The boot entry `tairitsu-web`'s `lifecycle.start` calls (`wit_platform.rs`
/// declares it as an `extern "C"` symbol).
#[unsafe(no_mangle)]
pub extern "C" fn tairitsu_component_bootstrap() {
    let platform = WitPlatform::new().expect("WitPlatform");
    // 1. Register first, so the first render happens inside a component whose
    //    hook slots (and therefore the counter's re-render binding) exist.
    let component_id = tairitsu_vdom::use_component(app);
    let first = tairitsu_vdom::with_component(component_id, app);
    // 2. Mount it; `mount_vnode_to_app` returns the element it mounted, and
    //    every later patch is addressed from it.
    let root = platform
        .mount_vnode_to_app(first.clone())
        .expect("mount the first render");
    tairitsu_web::init_runtime(root);
    // 3. The baseline the next render diffs against.
    tairitsu_vdom::runtime::store_initial_vnode(component_id, first);
}
