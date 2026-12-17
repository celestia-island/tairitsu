use tairitsu_hooks::use_signal;
use tairitsu_macros::rsx;
use tairitsu_vdom::{runtime, VNode, VText};
use tairitsu_web::{init_runtime, WitPlatform};

// The app root keeps the conventional `App` name, so the generated project
// compiles without a non_snake_case warning.
#[allow(non_snake_case)]
fn App() -> VNode {
    // The counter lives in the app component's hook slot: `use_signal` hands
    // back the SAME signal on every render of this component, so a `set` in a
    // click handler marks the app dirty and the next frame diffs against the
    // value that is on screen. A plain `Signal::new` would rebuild at 0 on
    // every render and the click would change nothing.
    let count = use_signal(|| 0i32);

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

    // 2. Render the first frame inside that component, so its hooks land in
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
