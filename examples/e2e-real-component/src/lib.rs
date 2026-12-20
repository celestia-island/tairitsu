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

/// The consumer half of `tairitsu-web`'s `resource-hooks` seam.
///
/// With `tairitsu-web/consumer-resource-hooks` enabled, `tairitsu-web`'s
/// `BrowserComponent` forwards the world's exported `resource-rewrite`,
/// `resource-provide` and `resource-clear` to the three C symbols defined
/// here — the same shape as `tairitsu_component_bootstrap` above. The fixture
/// has no resource loader, so the stand-in below copies what each call carries
/// into a tiny in-memory table: the seam's payload handling is what this
/// example pins.
///
/// The seam hands over the already-lowered canonical ABI as `(ptr, len)`
/// pairs that are valid only for the call; the UTF-8 policy is the one
/// documented on the forwarding arm: a payload that fails `str::from_utf8`
/// drops the whole call without panicking, and `resource_clear` answers `0`
/// from such a call. `len == 0` is empty and never dereferences `ptr`.
///
/// Build and test this half with:
///
/// ```text
/// cargo build -p tairitsu-e2e-real-component --target wasm32-wasip2 \
///     --features consumer-resource-hooks
/// cargo test -p tairitsu-e2e-real-component --features consumer-resource-hooks --lib
/// ```
#[cfg(feature = "consumer-resource-hooks")]
mod resource_hooks_consumer {
    use std::cell::RefCell;

    /// What the hooks installed, kept so the seam's payloads are observable on
    /// the host. The real consumer (midori) applies them to its resource
    /// loader instead.
    #[derive(Default)]
    struct Installed {
        rewrites: Vec<(String, String)>,
        provided: Vec<(String, Vec<u8>)>,
        cleared: Vec<String>,
    }

    thread_local! {
        static INSTALLED: RefCell<Installed> = RefCell::new(Installed::default());
    }

    /// Copy one `(ptr, len)` pair as UTF-8 text; `None` when the bytes are
    /// not UTF-8, in which case the caller drops the call and never panics.
    ///
    /// # Safety
    ///
    /// `ptr` must be valid for reads of `len` bytes for the duration of the
    /// call — the seam's pointer contract. `ptr` is not dereferenced when
    /// `len == 0`, so it may be a dangling aligned pointer.
    unsafe fn copy_text(ptr: *const u8, len: usize) -> Option<String> {
        if len == 0 {
            return Some(String::new());
        }
        // SAFETY: the caller upholds the seam's pair contract.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        std::str::from_utf8(bytes).ok().map(str::to_owned)
    }

    /// Copy one `(ptr, len)` pair as bytes. Unlike the URLs these carry no
    /// UTF-8 requirement, so every byte sequence is kept.
    ///
    /// # Safety
    ///
    /// Same as [`copy_text`].
    unsafe fn copy_bytes(ptr: *const u8, len: usize) -> Vec<u8> {
        if len == 0 {
            return Vec::new();
        }
        // SAFETY: the caller upholds the seam's pair contract.
        unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
    }

    /// `tairitsu-browser:full/resource-hooks@0.2.0#resource-rewrite`.
    #[unsafe(no_mangle)]
    pub extern "C" fn tairitsu_component_resource_rewrite(
        from_ptr: *const u8,
        from_len: usize,
        to_ptr: *const u8,
        to_len: usize,
    ) {
        // SAFETY: `from_ptr`/`from_len` and `to_ptr`/`to_len` are the two
        // `string` payloads of one call, valid until this function returns.
        let (from, to) = unsafe { (copy_text(from_ptr, from_len), copy_text(to_ptr, to_len)) };
        let (Some(from), Some(to)) = (from, to) else {
            // Not UTF-8: drop the whole call rather than install half a rule
            // or panic across the component boundary.
            return;
        };
        INSTALLED.with(|installed| installed.borrow_mut().rewrites.push((from, to)));
    }

    /// `tairitsu-browser:full/resource-hooks@0.2.0#resource-provide`.
    #[unsafe(no_mangle)]
    pub extern "C" fn tairitsu_component_resource_provide(
        url_ptr: *const u8,
        url_len: usize,
        bytes_ptr: *const u8,
        bytes_len: usize,
    ) {
        // SAFETY: the pairs are the `string` and `list<u8>` payloads of one
        // call, valid until this function returns.
        let (url, payload) = unsafe {
            (
                copy_text(url_ptr, url_len),
                copy_bytes(bytes_ptr, bytes_len),
            )
        };
        let Some(url) = url else {
            // Not UTF-8: drop the provided copy, never panic.
            return;
        };
        INSTALLED.with(|installed| installed.borrow_mut().provided.push((url, payload)));
    }

    /// `tairitsu-browser:full/resource-hooks@0.2.0#resource-clear`; `0` means
    /// nothing was removed, non-zero means something was.
    #[unsafe(no_mangle)]
    pub extern "C" fn tairitsu_component_resource_clear(url_ptr: *const u8, url_len: usize) -> i32 {
        // SAFETY: the pair is the `string` payload of one call, valid until
        // this function returns.
        let Some(url) = (unsafe { copy_text(url_ptr, url_len) }) else {
            // Not UTF-8: no conforming call could have installed it, so
            // nothing is removed; answering `0` is the no-panic failure.
            return 0;
        };
        INSTALLED.with(|installed| {
            let mut state = installed.borrow_mut();
            let before = state.provided.len();
            state.provided.retain(|(kept, _)| kept != &url);
            let removed = state.provided.len() != before;
            state.cleared.push(url);
            if removed {
                1
            } else {
                0
            }
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn reset() {
            INSTALLED.with(|installed| *installed.borrow_mut() = Installed::default());
        }

        #[test]
        fn empty_pairs_never_dereference_and_copy_nothing() {
            // `NonNull::dangling()` is aligned and non-null with no backing
            // bytes; `len == 0` must not read it.
            let dangling = std::ptr::NonNull::<u8>::dangling().as_ptr();
            // SAFETY: `len` is 0, so the pointer is never dereferenced.
            unsafe {
                assert_eq!(copy_text(dangling, 0).as_deref(), Some(""));
                assert_eq!(copy_bytes(dangling, 0), Vec::<u8>::new());
            }
        }

        #[test]
        fn invalid_utf8_payloads_are_dropped_without_panicking() {
            reset();
            let bad = [0xffu8, 0xfe];
            let good_url = b"https://example.test/scene.toml";
            let good_bytes = [7u8, 8, 9];
            // SAFETY: every pointer is a live slice's start for its length.
            unsafe {
                assert_eq!(copy_text(bad.as_ptr(), bad.len()), None);
                assert_eq!(
                    copy_text(good_url.as_ptr(), good_url.len()).as_deref(),
                    Some("https://example.test/scene.toml")
                );
            }
            tairitsu_component_resource_rewrite(
                bad.as_ptr(),
                bad.len(),
                good_url.as_ptr(),
                good_url.len(),
            );
            tairitsu_component_resource_provide(
                bad.as_ptr(),
                bad.len(),
                good_bytes.as_ptr(),
                good_bytes.len(),
            );
            assert_eq!(
                tairitsu_component_resource_clear(bad.as_ptr(), bad.len()),
                0
            );
            INSTALLED.with(|installed| {
                let state = installed.borrow();
                assert!(state.rewrites.is_empty());
                assert!(state.provided.is_empty());
                assert!(state.cleared.is_empty());
            });
        }

        #[test]
        fn the_three_symbols_forward_the_call_payloads() {
            reset();
            let from = b"scene/";
            let to = b"https://mirror.example/scene/";
            tairitsu_component_resource_rewrite(from.as_ptr(), from.len(), to.as_ptr(), to.len());
            let url = b"scene/cube.glb";
            let payload = [1u8, 2, 3, 4];
            tairitsu_component_resource_provide(
                url.as_ptr(),
                url.len(),
                payload.as_ptr(),
                payload.len(),
            );
            assert_eq!(
                tairitsu_component_resource_clear(url.as_ptr(), url.len()),
                1
            );
            assert_eq!(
                tairitsu_component_resource_clear(url.as_ptr(), url.len()),
                0
            );
            INSTALLED.with(|installed| {
                let state = installed.borrow();
                assert_eq!(
                    state.rewrites,
                    vec![(
                        "scene/".to_owned(),
                        "https://mirror.example/scene/".to_owned()
                    )]
                );
                assert!(state.provided.is_empty());
                assert_eq!(
                    state.cleared,
                    vec!["scene/cube.glb".to_owned(), "scene/cube.glb".to_owned()]
                );
            });
        }
    }
}
