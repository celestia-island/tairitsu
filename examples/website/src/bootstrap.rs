//! The bootstrap order the guides teach, as code the tests can run.
//!
//! ```text
//! use_component          register the app's component
//! with_component         run the first frame inside that component
//! init_runtime           install the scheduler and the patch applier
//! store_initial_vnode    record the baseline the first update diffs against
//! ```
//!
//! The order is load-bearing. A first frame rendered before `use_component`
//! puts every `use_signal` of that frame in a throwaway component: the signal
//! remembers the throwaway id, so later `set` calls mark a component nothing
//! renders and the update disappears with no error (issue #217).
//! `packages/bootstrap-order` (the `bootstrap-order` gate) keeps this order and
//! the docs snippet in step; `tests/bootstrap_order.rs` pins what the order buys.

use std::cell::RefCell;
use std::rc::Rc;

use tairitsu_vdom::{
    runtime::{self, ComponentId},
    VNode,
};

/// The embedder half of the bootstrap, abstracted so the order can be driven
/// off-target (the real embedder is the WIT platform; the tests use a recorder).
pub trait BootstrapHost {
    /// Mount the first frame and return the element diff patches are addressed
    /// from.
    ///
    /// The element this returns is what `init_runtime` must be given — not the
    /// mount parent: patches are relative to the rendered root, and the mount
    /// parent resolves top-level patch indexes one level too high, which drops
    /// every update after the first.
    fn mount_first_frame(&mut self, vnode: VNode) -> anyhow::Result<u64>;

    /// Hand the runtime the element the patches are addressed from.
    fn init_runtime(&mut self, root_element: u64);
}

/// What a boot leaves behind: the app's component (every first-frame signal
/// must be bound to it) and the vnode that is now the stored baseline.
pub struct Booted {
    pub component_id: ComponentId,
    pub vnode: VNode,
}

/// Boot an app in the documented order.
///
/// The first two steps are the load-bearing ones, and they are the two the
/// tests pin:
///
/// * **register first.** The app's render function is registered before
///   anything renders, so the first frame and every later re-render are the
///   same component `use_component` returned.
/// * **the first frame runs inside that component.** `with_component` opens
///   the component's hook space for the frame, so a `use_signal` created by
///   the frame is slotted on the app's component rather than a throwaway one.
///
/// The two tail steps are each constrained by what they act on, not by their
/// position relative to each other:
///
/// * `init_runtime` must precede any `set` — it installs the scheduler and the
///   patch applier, and before that a re-render is computed with its patches
///   dropped for want of an applier.
/// * `store_initial_vnode` must be given the vnode the host actually mounted;
///   that vnode is the baseline the first update diffs against.
///
/// Swapping those two keeps every test in `tests/bootstrap_order.rs` green, so
/// nothing here depends on one following the other.
pub fn boot_app<H, R>(host: &mut H, render: R) -> anyhow::Result<Booted>
where
    H: BootstrapHost,
    R: FnMut() -> VNode + 'static,
{
    // The registered function and the first frame are the same closure, so the
    // vnode the host mounts is the component's own render output and not a
    // look-alike's.
    let render_fn = Rc::new(RefCell::new(render));

    let for_runtime = Rc::clone(&render_fn);
    let component_id = runtime::use_component(move || (for_runtime.borrow_mut())());

    let vnode = runtime::with_component(component_id, || (render_fn.borrow_mut())());

    let root_element = host.mount_first_frame(vnode.clone())?;
    host.init_runtime(root_element);

    runtime::store_initial_vnode(component_id, vnode.clone());

    Ok(Booted {
        component_id,
        vnode,
    })
}

/// The real embedder: the WIT platform plus the web runtime wiring.
#[cfg(target_family = "wasm")]
pub struct WitBootstrapHost {
    platform: tairitsu_web::WitPlatform,
}

#[cfg(target_family = "wasm")]
impl WitBootstrapHost {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            platform: tairitsu_web::WitPlatform::new()?,
        })
    }
}

#[cfg(target_family = "wasm")]
impl BootstrapHost for WitBootstrapHost {
    fn mount_first_frame(&mut self, vnode: VNode) -> anyhow::Result<u64> {
        Ok(self.platform.mount_vnode_to_app(vnode)?.as_raw())
    }

    fn init_runtime(&mut self, root_element: u64) {
        tairitsu_web::init_runtime(tairitsu_web::WitElement::from_raw(root_element));
    }
}

/// The non-wasm embedder: there is no DOM to mount into, so the first frame is
/// still rendered through the same order but nothing is handed to a host.
///
/// This exists so `run_app` has ONE code path instead of a `cfg` fork that
/// can drift from the wasm one.
#[cfg(not(target_family = "wasm"))]
pub struct NativeHost;

#[cfg(not(target_family = "wasm"))]
impl BootstrapHost for NativeHost {
    fn mount_first_frame(&mut self, vnode: VNode) -> anyhow::Result<u64> {
        // No host element: report the vnode's own (absent) handle. The render
        // still happened, which is the point of the native lane.
        let _ = vnode;
        Ok(0)
    }

    fn init_runtime(&mut self, root_element: u64) {
        let _ = root_element;
    }
}

/// The platform the app boots on: the WIT embedder on wasm, the null embedder
/// everywhere else.
#[cfg(target_family = "wasm")]
pub fn platform_host() -> anyhow::Result<WitBootstrapHost> {
    WitBootstrapHost::new()
}

#[cfg(not(target_family = "wasm"))]
pub fn platform_host() -> anyhow::Result<NativeHost> {
    Ok(NativeHost)
}
