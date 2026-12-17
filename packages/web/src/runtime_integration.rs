//! Runtime integration for web platforms.
//!
//! This module provides functions to integrate the reactive runtime
//! with the web platform's DOM manipulation capabilities.

use anyhow::Result;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use tairitsu_vdom::Patch;

use crate::WitElement;

/// Initialize the reactive runtime with web platform callbacks.
///
/// This function should be called once during app initialization to set up
/// the connection between the reactive runtime and the DOM.
///
/// # Arguments
///
/// * `root_element` - The root DOM element where patches will be applied
///
/// # Example
///
/// ```no_run
/// use tairitsu_web::init_runtime;
/// use tairitsu_web::WitElement;
///
/// # fn main() -> anyhow::Result<()> {
/// let root = WitElement::from_raw(0); // Your root element handle
/// init_runtime(root);
/// # Ok(())
/// # }
/// ```
#[cfg(feature = "wit-bindings")]
pub fn init_runtime(root_element: WitElement) {
    let root_ref: Rc<RefCell<WitElement>> = Rc::new(RefCell::new(root_element));

    #[cfg(target_family = "wasm")]
    {
        tairitsu_vdom::events::register_event_control_functions(
            crate::wit_platform::prevent_event_default,
            |handle| {
                crate::wit_platform::wasm_impl::bindings::tairitsu_browser::full::event_target::stop_propagation(handle);
            },
        );
    }

    tairitsu_vdom::runtime::set_schedule_callback({
        move |callback: Box<dyn FnOnce()>| {
            // Use the WIT bindings directly for requestAnimationFrame
            #[cfg(target_family = "wasm")]
            {
                let callback_id = crate::wit_platform::wasm_impl::next_callback_id();
                crate::wit_platform::wasm_impl::ANIMATION_CALLBACKS.with(|m| {
                    m.borrow_mut().insert(
                        callback_id,
                        Some(Box::new(move |_timestamp| {
                            callback();
                        })),
                    );
                });
                crate::wit_platform::wasm_impl::bindings::tairitsu_browser::full::platform_helpers::request_animation_frame(callback_id);
            }
            #[cfg(not(target_family = "wasm"))]
            {
                let _ = callback;
                tracing::error!("request_animation_frame is only available on wasm32 targets");
            }
        }
    });

    // Follow the root when a ReplaceNode lands on it. root_ref is what every
    // later patch batch is addressed from; without this it keeps pointing at
    // the node that was replaced, and every patch after the first root swap is
    // applied to a detached tree while the document shows nothing.
    //
    // The hook fires from inside apply_patches, which holds a borrow on
    // root_ref for the whole batch, so it must not write root_ref directly:
    // it parks the new handle in a Cell and the next batch (and the reconcile
    // guard) pick it up before borrowing.
    let pending_root: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    {
        let pending: Rc<Cell<Option<u64>>> = Rc::clone(&pending_root);
        tairitsu_vdom::runtime::set_root_replaced_callback(move |new_handle| {
            pending.set(Some(new_handle));
        });
    }
    let take_root: Rc<dyn Fn() -> WitElement> = Rc::new({
        let root_ref = Rc::clone(&root_ref);
        let pending = Rc::clone(&pending_root);
        move || -> WitElement {
            if let Some(h) = pending.take() {
                *root_ref.borrow_mut() = WitElement::from_raw(h);
            }
            root_ref.borrow().clone()
        }
    });

    // Reconcile guard: after every patch batch, compare the live DOM child
    // count at the mount root against the fresh vnode's expectation. A
    // mismatch means the stored vnode baseline and the DOM drifted apart
    // (one mis-landed patch is permanent without this) — repair by clearing
    // the root and re-rendering the vnode in place (root identity is kept,
    // so embedder-captured roots stay valid).
    tairitsu_vdom::runtime::set_reconcile_callback({
        // Only the wasm body reads this; on a native target the binding is
        // unused, so it carries the underscore.
        let take_root_reconcile: Rc<dyn Fn() -> WitElement> = Rc::clone(&take_root);
        move |component_id: tairitsu_vdom::ComponentId,
              expected: usize,
              vnode: tairitsu_vdom::VNode| {
            #[cfg(target_family = "wasm")]
            {
                use tairitsu_vdom::platform::DomOps;
                let root = take_root_reconcile();
                let Ok(platform) = crate::WitPlatform::new() else {
                    return;
                };
                let actual = {
                    let nodes = crate::wit_platform::wasm_impl::bindings::tairitsu_browser::full::node::get_child_nodes(root.as_raw());
                    crate::wit_platform::wasm_impl::bindings::tairitsu_browser::full::node_list::get_length(nodes) as usize
                };
                if actual == expected {
                    return;
                }
                tracing::warn!(
                    "reconcile guard: component {} DOM/ vnode child count drift (dom={}, vnode={}) — re-rendering root in place",
                    component_id,
                    actual,
                    expected
                );
                crate::wit_platform::wasm_impl::with_render_component(component_id, || {
                    crate::wit_platform::wasm_impl::clear_patch_memo();
                    crate::wit_platform::wasm_impl::bindings::tairitsu_browser::full::node::set_text_content(root.as_raw(), Some(""));
                    if let Err(e) = crate::wit_platform::wasm_impl::replace_element_content(
                        &platform, &root, &vnode,
                    ) {
                        tracing::error!("reconcile guard repair failed: {:?}", e);
                    }
                });
            }
            #[cfg(not(target_family = "wasm"))]
            {
                let _ = (component_id, expected, vnode);
            }
        }
    });

    // Set up the apply_patches callback
    tairitsu_vdom::runtime::set_apply_patches_callback({
        let take_root_apply: Rc<dyn Fn() -> WitElement> = Rc::clone(&take_root);
        move |component_id: tairitsu_vdom::ComponentId, patches: Vec<Patch>| {
            let root = take_root_apply();
            #[cfg(target_family = "wasm")]
            {
                if let Ok(platform) = crate::WitPlatform::new() {
                    crate::wit_platform::wasm_impl::with_render_component(component_id, || {
                        if let Err(e) = platform.apply_patches(&root, &patches) {
                            tracing::error!("Failed to apply patches: {:?}", e);
                        }
                    });
                } else {
                    tracing::error!("Failed to create platform for patch application");
                }
            }
            #[cfg(not(target_family = "wasm"))]
            {
                let _ = (root, patches, component_id);
                tracing::error!("apply_patches is only available on wasm32 targets");
            }
        }
    });

    tracing::info!("Runtime initialized with web platform callbacks");
}

/// A component renderer that integrates with the reactive runtime.
///
/// This struct provides a way to render components that automatically
/// update when their signals change.
#[cfg(feature = "wit-bindings")]
pub struct ComponentRenderer {
    root_element: Rc<RefCell<WitElement>>,
}

#[cfg(feature = "wit-bindings")]
impl ComponentRenderer {
    /// Create a new component renderer.
    ///
    /// # Arguments
    ///
    /// * `root_element` - The root DOM element for rendering
    pub fn new(root_element: WitElement) -> Self {
        Self {
            root_element: Rc::new(RefCell::new(root_element)),
        }
    }

    /// Initialize the runtime with this renderer's root element.
    pub fn init_runtime(&self) {
        let root = *self.root_element.borrow();
        init_runtime(root);
    }

    /// Mount a VNode to the root element, returning the rendered root.
    pub fn mount(&self, vnode: tairitsu_vdom::VNode) -> Result<crate::WitElement> {
        #[cfg(target_family = "wasm")]
        {
            if let Ok(platform) = crate::WitPlatform::new() {
                platform.mount_vnode_to_app(vnode)
            } else {
                anyhow::bail!("Failed to create platform for mounting")
            }
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let _ = vnode;
            anyhow::bail!("mount is only available on wasm32 targets")
        }
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn test_init_runtime() {
        // This test verifies that the runtime can be initialized
        // In a real environment, this would require an actual WASM context
        // For now, we just test that the function compiles
    }
}
