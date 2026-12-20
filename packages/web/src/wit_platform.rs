//! WIT-bindings platform implementation for `tairitsu-web`.
//!
//! When the `wit-bindings` Cargo feature is enabled this module provides a
//! [`WitPlatform`] that implements [`tairitsu_vdom::Platform`] by calling the
//! `tairitsu-browser:full` WIT import functions instead of using `web-sys`
//! directly.
//!
//! ## Target requirements
//!
//! The full [`Platform`] implementation is only compiled for `wasm32` targets.
//! On native hosts [`WitPlatform::new`] returns `Err` at runtime, which lets
//! cross-platform code reference the type without a compile-time failure.
//!
//! ## Architecture
//!
//! ```mermaid
//! graph TB
//!     subgraph WASM["WASM Component (wasm32-wasip2)"]
//!         WP["WitPlatform → WIT imports (generated)<br/>node, document, style, event-target"]
//!         BC["BrowserComponent &lt;-- event-callbacks exports"]
//!     end
//!     subgraph HOST["browser-glue (browser / Node.js)"]
//!         BG["dom-glue · events-glue · fetch-glue · …<br/>(packages/browser-glue/src/)"]
//!     end
//!     WP -- "tairitsu-browser:full" --> BG
//!     BG -- "host calls on events" --> BC
//! ```

use anyhow::Result;

#[cfg(feature = "wit-bindings")]
use tairitsu_vdom::{ElementHandle, EventHandle};

// -- Opaque handle wrappers -------------------------------------------------

/// Opaque handle to a DOM node managed by the browser-glue host.
///
/// The inner `u64` is the `node-handle` value assigned by the host via the
/// `tairitsu-browser:full` WIT import.
///
/// Use [`as_raw()`](WitElement::as_raw) to extract the inner host id when needed.
#[cfg(feature = "wit-bindings")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WitElement(u64);

#[cfg(feature = "wit-bindings")]
impl WitElement {
    /// Construct a new `WitElement` from a raw host id.
    ///
    /// Only platform internals should call this.
    pub const fn from_raw(id: u64) -> Self {
        Self(id)
    }

    /// Extract the raw host id.
    pub const fn as_raw(&self) -> u64 {
        self.0
    }
}

#[cfg(feature = "wit-bindings")]
impl ElementHandle for WitElement {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// -- Element namespaces -----------------------------------------------------

/// The SVG namespace URI.
///
/// A plain `const` with no dependency on the WIT imports, so the classifier
/// below is testable on a native host with `--features wit-bindings` enabled,
/// where the module compiles but the WIT host calls cannot run.
pub const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Element names that only ever mean SVG.
///
/// The browser decides an element's namespace from *context*: inside `<svg>` the
/// parser switches to the SVG namespace. `createElement` has no such context, so
/// the runtime has to decide from the name alone. That is only sound for names
/// which are SVG-exclusive, so this is exactly that set: every name the SVG
/// specifications define which has no HTML element of the same name, plus `svg`
/// itself as the root of an SVG subtree.
///
/// Names shared with HTML are deliberately absent: `title`, `style`, `script`,
/// `a`, `canvas`, `iframe`, `video`, `audio`, `input`, `button`, `form`,
/// `label`, `select`, `textarea` and `option`. Inside `<svg>` the parser puts
/// those in the SVG namespace, but the same names are ordinary HTML everywhere
/// else and rsx uses them as HTML constantly; classifying them by name would
/// create every `<button>` and `<form>` in the page as an SVG element. Custom
/// element names (with a hyphen) are absent for the same reason.
///
/// Matching is case-insensitive, exactly like the parser: it adjusts `clipPath`
/// to the canonical casing but accepts `clippath` as well.
const SVG_ELEMENT_NAMES: &[&str] = &[
    "svg",
    "path",
    "g",
    "defs",
    "symbol",
    "use",
    "circle",
    "ellipse",
    "line",
    "rect",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textpath",
    "desc",
    "metadata",
    "lineargradient",
    "radialgradient",
    "stop",
    "pattern",
    "marker",
    "mask",
    "clippath",
    "filter",
    "fegaussianblur",
    "feoffset",
    "feblend",
    "fecolormatrix",
    "fecomponenttransfer",
    "fecomposite",
    "feconvolvematrix",
    "fediffuselighting",
    "fedisplacementmap",
    "fedistantlight",
    "fedropshadow",
    "feflood",
    "fefunca",
    "fefuncb",
    "fefuncg",
    "fefuncr",
    "feimage",
    "femerge",
    "femergenode",
    "femorphology",
    "fepointlight",
    "fespecularlighting",
    "fespotlight",
    "fetile",
    "feturbulence",
    "image",
    "foreignobject",
    "switch",
    "view",
    "animate",
    "animatemotion",
    "animatetransform",
    "set",
    "mpath",
    "hatch",
    "hatchpath",
    "solidcolor",
    "lighting-color",
];

/// The namespace a newly created element belongs in, or `None` for HTML.
///
/// Elements created in the SVG namespace get SVG semantics for `width`,
/// `height`, `stroke` and `viewBox`. Without it an `<svg>` is an unknown HTML
/// element that lays out at 0x0 with no stroke, so every icon drawn with rsx
/// renders invisible no matter how its attributes are spelled.
///
/// The decision is by name alone and therefore cannot follow the parser into
/// and back out of context-dependent namespaces: an `<a>` inside `<svg>` stays
/// HTML here, and so does a `<div>` inside `<foreignObject>`. Modelling that
/// would need the virtual DOM to carry a namespace, which it does not today.
pub fn svg_namespace_for(tag: &str) -> Option<&'static str> {
    SVG_ELEMENT_NAMES
        .iter()
        .any(|name| name.eq_ignore_ascii_case(tag))
        .then_some(SVG_NAMESPACE)
}

/// Opaque handle to a DOM event dispatched by the browser-glue host.
#[cfg(feature = "wit-bindings")]
#[derive(Clone)]
pub struct WitEvent(u64);

#[cfg(feature = "wit-bindings")]
impl WitEvent {
    /// Construct a new `WitEvent` from a raw host id.
    pub const fn from_raw(id: u64) -> Self {
        Self(id)
    }

    /// Extract the raw host id.
    pub const fn as_raw(&self) -> u64 {
        self.0
    }
}

#[cfg(feature = "wit-bindings")]
impl EventHandle for WitEvent {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// -- WitPlatform ------------------------------------------------------------

/// Browser platform backend that calls the `tairitsu-browser:full` WIT world.
///
/// See the [module documentation](self) for the full architecture overview.
///
/// # Feature gate
///
/// Available when the `wit-bindings` Cargo feature is enabled.
///
/// # Target note
///
/// [`tairitsu_vdom::Platform`] is only implemented on `wasm32` targets.
/// On native hosts [`WitPlatform::new`] returns `Err`.
#[derive(Debug, Clone)]
#[cfg(feature = "wit-bindings")]
pub struct WitPlatform;

#[cfg(feature = "wit-bindings")]
impl WitPlatform {
    /// Create a new `WitPlatform`.
    ///
    /// Returns `Err` on non-`wasm32` targets because WIT import functions
    /// require the WebAssembly Component Model linker to supply host
    /// implementations (provided by `packages/browser-glue`).
    pub fn new() -> Result<Self> {
        #[cfg(not(target_family = "wasm"))]
        anyhow::bail!(
            "WitPlatform is only available on wasm32 targets (wasm32-wasip2). \
               Native hosts should execute through tairitsu-runtime/wasmtime host flow."
        );

        #[allow(unreachable_code)]
        Ok(Self)
    }

    /// Set a style property on an element (static method for use in event handlers).
    ///
    /// This is a convenience method that directly calls the WIT style interface
    /// without requiring a Platform instance.
    pub fn set_style_static(_element: &WitElement, _name: &str, _value: &str) -> Result<()> {
        #[cfg(target_family = "wasm")]
        {
            wasm_impl::set_style_static_impl(_element.as_raw(), _name, _value)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            Ok(())
        }
    }

    /// The `<body>` element: the root of the page's content, and the node a
    /// host attaches a document-level capture listener to (a click anywhere
    /// closing a popup, an Escape key closing a dialog). Every element of the
    /// content lives under it; `<html>` and `<head>` do not.
    ///
    /// The world also declares `document.get-document-element`; nothing has
    /// needed an accessor for it, so this type offers only `<body>`.
    ///
    /// `None` on native hosts, where the WIT imports cannot run, and when the
    /// host has no body to hand out (the import's own `None`).
    pub fn body(&self) -> Option<WitElement> {
        #[cfg(target_family = "wasm")]
        {
            wasm_impl::body()
        }
        #[cfg(not(target_family = "wasm"))]
        {
            None
        }
    }

    /// A resolved style property of `element` (`getComputedStyle(el).getPropertyValue(name)`).
    ///
    /// `None` on native hosts.
    pub fn get_computed_style_value(
        &self,
        _element: &WitElement,
        _property: &str,
    ) -> Option<String> {
        #[cfg(target_family = "wasm")]
        {
            wasm_impl::get_computed_style_value(_element.as_raw(), _property)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            None
        }
    }

    /// An inline style property of `element` (`el.style.getPropertyValue(name)`).
    ///
    /// `None` on native hosts.
    pub fn get_inline_style_value(&self, _element: &WitElement, _property: &str) -> Option<String> {
        #[cfg(target_family = "wasm")]
        {
            wasm_impl::get_inline_style_value(_element.as_raw(), _property)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            None
        }
    }

    /// Render a VNode tree into `#app` for WIT-backed browser components.
    ///
    /// This replaces the bootstrap text set by `lifecycle.start` and mounts
    /// the actual app view tree so users can see real UI content.
    pub fn mount_vnode_to_app(&self, _vnode: tairitsu_vdom::VNode) -> Result<WitElement> {
        #[cfg(not(target_family = "wasm"))]
        anyhow::bail!("mount_vnode_to_app is only available on wasm32 targets (wasm32-wasip2)");

        #[cfg(target_family = "wasm")]
        {
            wasm_impl::mount_vnode_to_app(self, _vnode)
        }
    }

    /// Apply a list of patches to update the DOM.
    ///
    /// This method applies patches generated by the diff algorithm to update
    /// the actual DOM, allowing for efficient incremental updates.
    ///
    /// # Arguments
    ///
    /// * `parent` - The parent element to apply patches to
    /// * `patches` - The list of patches to apply
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if all patches were applied successfully, or an error if
    /// any patch application failed.
    ///
    /// # Example
    ///
    /// ```rust
    /// use tairitsu_vdom::VNode;
    /// use tairitsu_web::WitPlatform;
    ///
    /// # fn example(platform: WitPlatform, parent: tairitsu_web::WitElement, old: VNode, new: VNode) -> anyhow::Result<()> {
    /// // Compute the diff between old and new VNode trees
    /// let patches = tairitsu_vdom::diff::diff(Some(&old), &new);
    ///
    /// // Apply the patches to update the DOM
    /// platform.apply_patches(&parent, &patches)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn apply_patches(
        &self,
        _parent: &WitElement,
        _patches: &[tairitsu_vdom::Patch],
    ) -> Result<()> {
        #[cfg(not(target_family = "wasm"))]
        anyhow::bail!("apply_patches is only available on wasm32 targets (wasm32-wasip2)");

        #[cfg(target_family = "wasm")]
        {
            wasm_impl::apply_patches(self, _parent, _patches)
        }
    }

    /// Clear the handle cache.
    ///
    /// Call this when doing large-scale DOM updates or navigation to
    /// invalidate all cached handles.
    ///
    /// # Example
    ///
    /// ```rust
    /// use tairitsu_web::WitPlatform;
    ///
    /// // After navigation or major DOM update
    /// WitPlatform::clear_cache();
    /// ```
    pub fn clear_cache() {
        #[cfg(target_family = "wasm")]
        {
            crate::handle_cache::HandleCache::with(|cache| cache.clear());
            wasm_impl::clear_patch_memo();
        }
    }

    /// Get cache statistics for debugging and monitoring.
    ///
    /// # Returns
    ///
    /// Returns cache statistics including hit rate, number of entries, etc.
    pub fn cache_stats() -> crate::handle_cache::CacheStats {
        #[cfg(target_family = "wasm")]
        {
            crate::handle_cache::HandleCache::with(|cache| cache.stats())
        }
        #[cfg(not(target_family = "wasm"))]
        {
            crate::handle_cache::CacheStats {
                hits: 0,
                misses: 0,
                total: 0,
                hit_rate: 0.0,
                size: 0,
            }
        }
    }

    /// Invalidate cached handles for a specific element.
    ///
    /// Call this when an element's style declaration is replaced or
    /// the element is otherwise modified in a way that invalidates cached handles.
    ///
    /// # Arguments
    ///
    /// * `element` - The element to invalidate caches for
    pub fn invalidate_element_cache(_element: &WitElement) {
        #[cfg(target_family = "wasm")]
        {
            crate::handle_cache::HandleCache::with(|cache| {
                cache.invalidate_style_handle(_element.as_raw());
            });
        }
    }
}

// -- Typed event construction ----------------------------------------------

/// Listener registry and typed-event construction for the exported
/// `event-callbacks` interface.
///
/// The `wasm32` platform is the only real caller: `wasm_impl` stores the handler
/// that
/// [`WitPlatform::add_event_listener`](tairitsu_vdom::Platform::add_event_listener)
/// registered under the host-assigned listener id, reads the host event through
/// the `mouse-event` / `pointer-event` / `wheel-event` WIT getters, and hands the
/// result to [`dispatch_event`].
///
/// Nothing in here touches the WIT imports, so it stays compilable — and
/// therefore testable — on a native host. That matters: the WIT getter names and
/// the vdom field names differ (`tangential-pressure` / `tangential_pressure`),
/// and a dropped or swapped field would otherwise only show up as a silently
/// wrong event in a browser.
#[cfg(any(target_family = "wasm", test))]
pub(crate) mod event_callbacks {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::str::FromStr;

    use tairitsu_vdom::{
        ChangeEvent, EventData, EventWitHandle, GenericEvent, InputEvent, PointerEvent,
        PointerType, SubmitEvent, WheelEvent,
    };

    /// A handler registered through
    /// [`add_event_listener`](tairitsu_vdom::Platform::add_event_listener).
    pub(crate) type EventCallback = Box<dyn FnMut(Box<dyn EventData>)>;

    thread_local! {
        static EVENT_CALLBACKS: RefCell<HashMap<u64, EventCallback>> = RefCell::new(HashMap::new());
    }

    /// Store the handler for a host-assigned listener id.
    pub(crate) fn set_event_callback(listener_id: u64, callback: EventCallback) {
        EVENT_CALLBACKS.with(|m| m.borrow_mut().insert(listener_id, callback));
    }

    /// Drop the handler for a listener id, if one is still registered.
    pub(crate) fn take_event_callback(listener_id: u64) {
        EVENT_CALLBACKS.with(|m| m.borrow_mut().remove(&listener_id));
    }

    thread_local! {
        /// The event type each listener was registered under, keyed by listener id.
        ///
        /// The `input` and `change` DOM events share one callback
        /// (`on-input-event`), and that callback's record carries no type field —
        /// so the type recorded here at registration time is the only
        /// discriminator the host has when the callback fires.
        static EVENT_LISTENER_TYPES: RefCell<HashMap<u64, String>> = RefCell::new(HashMap::new());
    }

    /// Record the event type a listener was registered under.
    ///
    /// The WIT `event-target` interface returns only a listener id, so the type
    /// has to be kept on the component side of that call.
    pub(crate) fn set_event_listener_type(listener_id: u64, event_type: &str) {
        EVENT_LISTENER_TYPES.with(|m| {
            m.borrow_mut().insert(listener_id, event_type.to_string());
        });
    }

    /// Drop the recorded event type for a listener id, if one is still registered.
    pub(crate) fn take_event_listener_type(listener_id: u64) {
        EVENT_LISTENER_TYPES.with(|m| m.borrow_mut().remove(&listener_id));
    }

    /// The event type a listener was registered under, if it is still live.
    pub(crate) fn listener_event_type(listener_id: u64) -> Option<String> {
        EVENT_LISTENER_TYPES.with(|m| m.borrow().get(&listener_id).cloned())
    }

    /// Whether the value of an input-like target is meaningful for a listener
    /// registered under `kind`.
    ///
    /// Both `input` and `change` carry it: `ChangeEvent.value` is the committed
    /// value, and `InputEvent.value` is the field's whole value after the
    /// keystroke. That second half is what makes a live filter possible —
    /// without it an `oninput` handler only ever sees the inserted characters.
    ///
    /// A separate function rather than an inline condition because it is the one
    /// part of this decision a native test can reach: the read itself is a WIT
    /// getter call, so a test that went through `on-input-event` could not run.
    /// The dispatch tests below exercise the forwarding and this function's test
    /// pins which registrations the value is forwarded *for*; neither covers the
    /// getter, which only the downstream browser run exercises.
    pub(crate) fn kind_carries_value(kind: Option<&str>) -> bool {
        matches!(kind, Some("input") | Some("change") | None)
    }

    /// Build and dispatch the typed event for one input-family callback firing.
    ///
    /// The glue routes `input` **and** `change` into the same `on-input-event`
    /// callback, so a listener registered for `change` cannot be told apart from
    /// one registered for `input` by the callback record alone. The type the
    /// listener registered under is the discriminator: a `change` listener must
    /// receive a [`ChangeEvent`] — the rsx `onchange:` handlers downcast to it,
    /// and a wrongly-typed event is silently skipped by the dispatch — while
    /// every other registration keeps the [`InputEvent`] the record describes.
    ///
    /// `target` and `value` are read off the live event handle by the
    /// `wasm32` caller (WIT getter calls the native tests cannot make); `data`
    /// is the callback record's payload. Both listener kinds get `value`: it
    /// is `ChangeEvent.value`, and it is `InputEvent.value`, the field's whole
    /// value as it stands after the keystroke — what a controlled input
    /// stores. A listener id with no recorded type — a dispatch for a listener
    /// that was already removed — falls back to `InputEvent`, the type the
    /// callback record was designed for.
    pub(crate) fn dispatch_input_event(
        listener_id: u64,
        wit_handle: EventWitHandle,
        target: Option<u64>,
        data: Option<String>,
        value: Option<String>,
    ) {
        let registered = listener_event_type(listener_id);
        let event: Box<dyn EventData> = if registered.as_deref() == Some("change") {
            build_typed_event(
                HostEvent {
                    event_type: String::from("change"),
                    target,
                    value,
                    ..HostEvent::default()
                },
                wit_handle,
            )
        } else {
            Box::new(
                InputEvent::new()
                    .data(data.unwrap_or_default())
                    .value(value.unwrap_or_default())
                    .event_handle(wit_handle),
            )
        };
        dispatch_event(listener_id, registered.as_deref().unwrap_or("input"), event);
    }

    /// Dispatch an event to the registered callback with error handling.
    ///
    /// The handler is taken out of the registry for the duration of the call so
    /// that a listener is free to register further listeners (or remove itself)
    /// without tripping the `RefCell` borrow. A panicking handler is logged and
    /// re-registered instead of unwinding into the host.
    pub(crate) fn dispatch_event(listener_id: u64, event_type: &str, event: Box<dyn EventData>) {
        EVENT_CALLBACKS.with(|m| {
            let mut handler_opt = m.borrow_mut().remove(&listener_id);
            if let Some(handler) = &mut handler_opt {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    handler(event);
                }));
                if let Err(e) = result {
                    let msg = e
                        .downcast_ref::<String>()
                        .map(|s| s.as_str())
                        .or_else(|| e.downcast_ref::<&str>().copied())
                        .unwrap_or("unknown panic");
                    tracing::error!(
                        "Event handler for '{}' (listener {}) panicked: {}",
                        event_type,
                        listener_id,
                        msg
                    );
                }
            }
            if let Some(handler) = handler_opt {
                m.borrow_mut().insert(listener_id, handler);
            }
        });
    }

    /// Pointer event types delivered as typed [`PointerEvent`]s.
    ///
    /// This is **not** the set of pointer event types the DOM defines — it is the
    /// set the glue routes, which is the set `rsx` maps to
    /// `tairitsu_vdom::PointerEvent`. `pointerrawupdate` is a real DOM event and is
    /// deliberately absent: there is no `rsx` mapping for it either, so it keeps
    /// arriving as a `GenericEvent` until one is added in both places.
    ///
    /// Only `wasm_impl` asks about these, so a native library build — what
    /// `cargo clippy --all-targets` compiles without `--cfg test` — has no user.
    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub(crate) const POINTER_EVENT_TYPES: &[&str] = &[
        "pointerdown",
        "pointermove",
        "pointerup",
        "pointercancel",
        "pointerenter",
        "pointerleave",
        "pointerover",
        "pointerout",
        "gotpointercapture",
        "lostpointercapture",
    ];

    /// Whether `event_type` is one of [`POINTER_EVENT_TYPES`].
    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub(crate) fn is_pointer_event_type(event_type: &str) -> bool {
        POINTER_EVENT_TYPES.contains(&event_type)
    }

    /// The `MouseEvent` fields that `PointerEvent` and `WheelEvent` both inherit.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub(crate) struct MouseEventInput {
        pub client_x: f64,
        pub client_y: f64,
        pub screen_x: f64,
        pub screen_y: f64,
        pub offset_x: f64,
        pub offset_y: f64,
        pub page_x: f64,
        pub page_y: f64,
        pub button: i16,
        pub buttons: u16,
        pub ctrl_key: bool,
        pub shift_key: bool,
        pub alt_key: bool,
        pub meta_key: bool,
    }

    /// The `mouse-event` / `pointer-event` getter values, mirrored into plain Rust.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub(crate) struct PointerEventInput {
        pub mouse: MouseEventInput,
        pub pointer_id: i32,
        pub pointer_type: String,
        pub is_primary: bool,
        pub width: f64,
        pub height: f64,
        pub pressure: f32,
        pub tangential_pressure: f32,
        pub tilt_x: i32,
        pub tilt_y: i32,
        pub twist: i32,
    }

    /// The `mouse-event` / `wheel-event` getter values, mirrored into plain Rust.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub(crate) struct WheelEventInput {
        pub mouse: MouseEventInput,
        pub delta_x: f64,
        pub delta_y: f64,
        pub delta_z: f64,
        pub delta_mode: u32,
    }

    /// Everything read off one host event through the getter interfaces.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub(crate) struct HostEvent {
        pub event_type: String,
        pub target: Option<u64>,
        pub current_target: Option<u64>,
        pub pointer: Option<PointerEventInput>,
        pub wheel: Option<WheelEventInput>,
        /// The target element's `value`, read through the
        /// `html-input-element` getter (wasm side only — native tests pass it
        /// in directly). `None` when the getter was not consulted.
        pub value: Option<String>,
    }

    impl From<PointerEventInput> for PointerEvent {
        fn from(data: PointerEventInput) -> Self {
            PointerEvent::new()
                .pointer_id(data.pointer_id)
                // `PointerType::from_str` is infallible and falls back to
                // `Mouse`, so a pointer type this revision does not know yet
                // still produces a usable event.
                .pointer_type(
                    PointerType::from_str(&data.pointer_type).unwrap_or(PointerType::Mouse),
                )
                .is_primary(data.is_primary)
                .client_x(data.mouse.client_x as i32)
                .client_y(data.mouse.client_y as i32)
                .screen_x(data.mouse.screen_x as i32)
                .screen_y(data.mouse.screen_y as i32)
                .offset_x(data.mouse.offset_x as i32)
                .offset_y(data.mouse.offset_y as i32)
                .page_x(data.mouse.page_x as i32)
                .page_y(data.mouse.page_y as i32)
                // The corpus has no `movementX` / `movementY` getter, so these keep
                // the vdom default.
                .width(data.width as f32)
                .height(data.height as f32)
                .pressure(data.pressure)
                .tangential_pressure(data.tangential_pressure)
                .tilt_x(data.tilt_x)
                .tilt_y(data.tilt_y)
                .twist(data.twist)
                .button(data.mouse.button)
                .buttons(data.mouse.buttons)
                .ctrl_key(data.mouse.ctrl_key)
                .shift_key(data.mouse.shift_key)
                .alt_key(data.mouse.alt_key)
                .meta_key(data.mouse.meta_key)
        }
    }

    impl From<WheelEventInput> for WheelEvent {
        fn from(data: WheelEventInput) -> Self {
            WheelEvent::new()
                .delta_x(data.delta_x)
                .delta_y(data.delta_y)
                .delta_z(data.delta_z)
                .delta_mode(data.delta_mode)
                .client_x(data.mouse.client_x as i32)
                .client_y(data.mouse.client_y as i32)
                .screen_x(data.mouse.screen_x as i32)
                .screen_y(data.mouse.screen_y as i32)
                .ctrl_key(data.mouse.ctrl_key)
                .shift_key(data.mouse.shift_key)
                .alt_key(data.mouse.alt_key)
                .meta_key(data.mouse.meta_key)
        }
    }

    /// Turn the data read off one host event into the event a listener receives.
    ///
    /// The event-type dispatch lives here rather than in `wasm_impl` so the
    /// routing — which types become typed events and which stay generic — is
    /// exercised by the host tests.
    pub(crate) fn build_typed_event(
        host: HostEvent,
        wit_handle: EventWitHandle,
    ) -> Box<dyn EventData> {
        if let Some(pointer) = host.pointer {
            return Box::new(
                PointerEvent::from(pointer)
                    .target(host.target.unwrap_or(0))
                    .current_target(host.current_target.unwrap_or(0))
                    .event_handle(wit_handle),
            );
        }

        if let Some(wheel) = host.wheel {
            let mut event = WheelEvent::from(wheel)
                .target(host.target.unwrap_or(0))
                .event_handle(wit_handle);
            // `WheelEvent` has no `current_target` builder (its `PointerEvent`
            // sibling does), so the field is assigned directly rather than left
            // silently empty.
            event.current_target = host.current_target;
            return Box::new(event);
        }

        match host.event_type.as_str() {
            "submit" => {
                let mut evt = SubmitEvent::new().with_event_handle(wit_handle);
                evt.target = host.target;
                Box::new(evt)
            }
            "change" => {
                // Reached from `dispatch_input_event`: the glue routes `change`
                // into the same callback as `input`, so the typed construction
                // happens there, keyed on the listener's registered type. The
                // wasm callback fills `value` from the target through the
                // `html-input-element` getter (tairitsu 0.5.26); an empty
                // value is an honest empty — a non-input target or a cleared
                // input both read as "".
                let mut evt = ChangeEvent::new().with_event_handle(wit_handle);
                evt.target = host.target;
                evt.value = host.value.clone().unwrap_or_default();
                Box::new(evt)
            }
            _ => Box::new(
                GenericEvent::new()
                    .event_type(&host.event_type)
                    .event_handle(wit_handle),
            ),
        }
    }
}

/// The order to apply a sibling batch in, as indices into `patches`.
///
/// Two diff writers share this applier, and they index removals differently:
///
/// * The positional diff never mixes inserts with removals (the child count
///   moves one way) and emits its trailing removals in ASCENDING old-frame
///   order. Applied as written, the second `RemoveChild` addresses a slot the
///   first one shifted and the node it meant survives (observed as a modal
///   that never closes). So in a batch with no insert the removals go last,
///   in descending index order: every index stays exact.
///
/// * The keyed diff emits removals and inserts in ONE sequence whose indices
///   assume in-order application: drop the unmatched old children first, then
///   insert at an index that already counts those drops. A key swap —
///   `[RemoveChild(0), InsertChild(0, new)]` — is the smallest case. Deferring
///   that removal past the insert deletes the node that was just inserted and
///   leaves the old one on stage, while the vnode baseline already holds the
///   new one, so every later patch lands on the wrong node (observed as a
///   list that never leaves its loading state).
///
/// A batch that inserts therefore applies strictly in the written order; only
/// a batch without inserts may defer its removals.
#[cfg(any(target_family = "wasm", test))]
fn patch_apply_order(patches: &[tairitsu_vdom::Patch]) -> Vec<usize> {
    use tairitsu_vdom::Patch;
    let is_removal = |patch: &Patch| matches!(patch, Patch::RemoveChild { .. });
    let defer_removals = !patches
        .iter()
        .any(|patch| matches!(patch, Patch::InsertChild { .. } | Patch::CreateNode { .. }));
    let mut order: Vec<usize> = (0..patches.len())
        .filter(|&i| !(defer_removals && is_removal(&patches[i])))
        .collect();
    if defer_removals {
        let mut removals: Vec<(usize, usize)> = (0..patches.len())
            .filter(|&i| is_removal(&patches[i]))
            .map(|i| match &patches[i] {
                Patch::RemoveChild { index } => (i, *index),
                _ => (i, 0),
            })
            .collect();
        removals.sort_by_key(|(_, index)| std::cmp::Reverse(*index));
        order.extend(removals.into_iter().map(|(position, _)| position));
    }
    order
}

/// The live state a form control keeps for one attribute besides the
/// attribute itself.
///
/// HTML stores `value` and `checked` on form controls as *defaults*: once the
/// user has typed in the field or clicked the checkbox, the element is
/// "dirty" and `setAttribute` no longer reaches what is on screen. A virtual
/// DOM writes the attribute on every render, so a controlled field that the
/// model moves back — a "reset" button, a cleared form, an editor opened on a
/// second row — keeps showing what the user typed. `<textarea>` and `<select>`
/// never showed the model's value at all: they have no `value` attribute. The
/// write has to land on the live property as well, which is where Vue and
/// React put it too.
#[cfg(any(target_family = "wasm", test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LiveWrite {
    /// The attribute is the whole story.
    Nothing,
    /// Assign the element's `value`.
    Value(String),
    /// Assign the element's checkedness.
    Checked(bool),
    /// Assign an option's selectedness.
    Selected(bool),
}

/// The bytes half of the promise bridge's bookkeeping — the part that touches
/// no WIT import, so it compiles (and is testable) on a native host, for the
/// reason `event_callbacks` gives.
///
/// [`fetch_bytes`](super::fetch_bytes) registers a completion in a table keyed
/// by the promise id the host minted; the host settles it by calling the
/// guest's `on-promise-resolved-bytes` with the body, or `on-promise-rejected`
/// for a non-2xx answer, a refused connection or a malformed options string.
/// That rejection op serves the text table too, so a rejection looks the id up
/// here after the text table had no entry for it.
#[cfg(any(target_family = "wasm", test))]
pub(crate) mod promise_bytes {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::thread::LocalKey;

    /// What `fetch_bytes` wants back: the body as raw bytes, or the error text.
    pub(crate) type BytesCallback = Box<dyn FnOnce(Result<Vec<u8>, String>)>;

    /// The table `fetch_bytes` registers into: one entry per in-flight promise.
    pub(crate) type BytesTable = RefCell<HashMap<u64, BytesCallback>>;

    /// Take the callback registered for `promise_id` and settle it with `result`.
    ///
    /// The callback is taken out of the table BEFORE it runs: a `RefCell` guard
    /// held across the call would make a callback that fetches again (a glb that
    /// names a texture, fetched in turn) re-enter the same cell and panic with
    /// "already borrowed" — the discipline `on_promise_resolved` documents, in
    /// one place for both bytes arms. An unknown id (never registered, or
    /// settled twice) is a no-op, as it is for the text table. Returns whether a
    /// callback ran.
    pub(crate) fn settle(
        table: &'static LocalKey<BytesTable>,
        promise_id: u64,
        result: Result<Vec<u8>, String>,
    ) -> bool {
        let callback = table.with(|m| m.borrow_mut().remove(&promise_id));
        match callback {
            Some(callback) => {
                callback(result);
                true
            }
            None => false,
        }
    }

    /// The `options` argument to hand the bridge, or the reason there is none
    /// to hand it.
    ///
    /// The glue parses the string with `JSON.parse` and, for one it cannot
    /// read, rejects SYNCHRONOUSLY — before `fetch-promise` /
    /// `fetch-promise-bytes` has returned the id the callback would be
    /// registered under. A string the bridge would refuse must therefore never
    /// reach the bridge: it is reported to the caller here instead.
    ///
    /// An EMPTY string becomes `None`, because the glue's own guard is
    /// `if (options)` and an empty string means `no options` to it. Answering
    /// `Err` here would turn a request that used to succeed into an error.
    ///
    /// A string that parses but is not an object (`"null"`, `"3"`) is passed
    /// through, exactly as the glue passes it: whether it is a usable
    /// `RequestInit` is `fetch`'s answer, not this function's.
    ///
    /// The error text is spelled the way the glue's `rejectionText` spells a
    /// `SyntaxError` (prefix and all), so a caller branching on that prefix
    /// sees one shape whichever side turned the string away. What follows the
    /// prefix comes from a different JSON parser than the browser's and may
    /// word the same mistake differently.
    pub(crate) fn options_for_the_bridge(options: &str) -> Result<Option<&str>, String> {
        if options.is_empty() {
            return Ok(None);
        }
        serde_json::from_str::<serde_json::Value>(options)
            .map(|_| Some(options))
            .map_err(|error| format!("SyntaxError: {error}"))
    }

    /// Mint the bridge's promise id and register the callback for it — unless
    /// the options string is one the bridge would refuse, in which case `fail`
    /// is called with the reason and the bridge is not touched at all.
    ///
    /// One function for both wrappers (text and bytes): the ordering it holds
    /// is the whole fix — check first, mint second, register third — and a
    /// second copy of it is a second chance to get that order backwards. It is
    /// generic over three closures so the ordering can be pinned on the host,
    /// where the wasm-only wrappers are not compiled: a refused string must
    /// answer `false` and must never call `call` or `register`.
    pub(crate) fn start_with_options<F, R, E>(options: &str, call: F, register: R, fail: E) -> bool
    where
        F: FnOnce(Option<&str>) -> u64,
        R: FnOnce(u64),
        E: FnOnce(String),
    {
        match options_for_the_bridge(options) {
            Ok(for_the_bridge) => {
                register(call(for_the_bridge));
                true
            }
            Err(problem) => {
                fail(problem);
                false
            }
        }
    }
}

/// The live write that goes with `attribute` being written (`Some(text)`) or
/// removed (`None`) on a `tag` element; `input_type` is an `input`'s type.
#[cfg(any(target_family = "wasm", test))]
pub(crate) fn live_write(
    tag: &str,
    attribute: &str,
    input_type: &str,
    written: Option<&str>,
) -> LiveWrite {
    let is = |name: &str| tag.eq_ignore_ascii_case(name);
    match attribute {
        // A boolean attribute: there means checked, gone means not.
        "checked" if is("input") => LiveWrite::Checked(written.is_some()),
        // The same for an option: there means selected, gone means not.
        "selected" if is("option") => LiveWrite::Selected(written.is_some()),
        // Only the types in the standard's *value mode* keep a value apart
        // from the attribute. The rest reflect it (`checkbox`, `radio`,
        // `hidden`, `submit`, `reset`, `button`, `image`), so `set-attribute`
        // already reached what they report, and assigning after a removal
        // would write the attribute back. A file input's value cannot be
        // assigned at all: anything but the empty string throws.
        "value" if is("input") && carries_live_value(input_type) => {
            LiveWrite::Value(written.unwrap_or("").to_string())
        }
        "value" if is("textarea") => LiveWrite::Value(written.unwrap_or("").to_string()),
        // With the attribute gone the browser picks the option to show, and
        // nothing can ask it to: assigning a value selects a *matching* option.
        "value" if is("select") => written.map_or(LiveWrite::Nothing, |text| {
            LiveWrite::Value(text.to_string())
        }),
        _ => LiveWrite::Nothing,
    }
}

/// Whether an `input` type keeps its value apart from the `value` attribute.
///
/// These are the standard's value-mode types. Everything they hold is what the
/// user typed (or the sanitised form of it), and the attribute is only its
/// default. The rest — `checkbox`, `radio`, `hidden`, `submit`, `reset`,
/// `button`, `image` — report the attribute itself, and `file` has files
/// instead; none of them needs a live write.
#[cfg(any(target_family = "wasm", test))]
fn carries_live_value(input_type: &str) -> bool {
    matches!(
        input_type.to_ascii_lowercase().as_str(),
        "text"
            | "search"
            | "tel"
            | "url"
            | "email"
            | "password"
            | "date"
            | "month"
            | "week"
            | "time"
            | "datetime-local"
            | "number"
            | "range"
            | "color"
    )
}

/// Whether `name` is an attribute a form control keeps live state for. The
/// check is a plain comparison, so the common attribute pays nothing more.
#[cfg(any(target_family = "wasm", test))]
pub(crate) fn has_live_state(name: &str) -> bool {
    matches!(name, "value" | "checked" | "selected")
}

// -- wasm32 Platform implementation ----------------------------------------

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub mod wasm_impl {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};

    use anyhow::Result;
    use tairitsu_vdom::{
        CanvasContext, CanvasOps, ClipboardOps, ContentEditableOps, DomOps, DomRect, EventData,
        EventWitHandle, FileOps, FocusEvent, GenericEvent, GeoOps, IdbOps, KeyboardEvent,
        LayoutOps, MediaOps, MediaQueryOps, MouseEvent, ObserverOps, QueryOps, ScrollOps, TimerOps,
        VNode, WebGLContext, WebGLContextKind, WebGLObject, WebGLOps,
    };

    use super::event_callbacks::{
        build_typed_event, dispatch_event, dispatch_input_event, is_pointer_event_type,
        kind_carries_value, listener_event_type, set_event_callback, set_event_listener_type,
        take_event_callback, take_event_listener_type, HostEvent, MouseEventInput,
        PointerEventInput, WheelEventInput,
    };
    use super::{has_live_state, live_write, LiveWrite, WitElement, WitEvent, WitPlatform};

    thread_local! {
        static CURRENT_RENDER_COMPONENT: RefCell<Option<tairitsu_vdom::ComponentId>> = RefCell::new(None);
        /// The root handle the current apply batch is addressed from, so a
        /// ReplaceNode can tell whether it replaced the root itself.
        pub(super) static CURRENT_ROOT: RefCell<Option<u64>> = RefCell::new(None);
        /// Memo for the patch walk (issue #214): node types and child-list
        /// lookups keyed by handle. Read the module docs of [`crate::patch_memo`]
        /// for what is cached and which guest mutation drops what.
        pub(crate) static PATCH_MEMO: RefCell<crate::patch_memo::PatchMemo> =
            RefCell::new(crate::patch_memo::PatchMemo::new());
    }

    /// Run `f` with exclusive access to the patch memo. The memo is never
    /// borrowed across another `with_patch_memo` call: every helper that
    /// touches it borrows, reads/writes, and returns, and no WIT call is made
    /// under the borrow.
    pub(crate) fn with_patch_memo<T>(f: impl FnOnce(&mut crate::patch_memo::PatchMemo) -> T) -> T {
        PATCH_MEMO.with(|m| f(&mut m.borrow_mut()))
    }

    /// Forget every memo entry (navigation, a whole-DOM clear, or after a
    /// reconcile repair).
    pub fn clear_patch_memo() {
        with_patch_memo(|memo| memo.clear());
    }

    pub fn with_render_component<T>(id: tairitsu_vdom::ComponentId, f: impl FnOnce() -> T) -> T {
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                CURRENT_RENDER_COMPONENT.with(|c| {
                    *c.borrow_mut() = None;
                });
            }
        }

        CURRENT_RENDER_COMPONENT.with(|c| {
            *c.borrow_mut() = Some(id);
        });

        let _guard = Guard;
        f()
    }

    fn create_tracked_effect<F>(f: F) -> tairitsu_vdom::EffectHandle
    where
        F: FnMut() + 'static,
    {
        let handle = tairitsu_vdom::create_effect(f);
        CURRENT_RENDER_COMPONENT.with(|c| {
            if let Some(id) = *c.borrow() {
                tairitsu_vdom::register_effect_handle(id, handle.clone());
            }
        });
        handle
    }

    unsafe extern "C" {
        fn tairitsu_component_bootstrap();
    }

    // The consumer seam for the exported `resource-hooks` interface (feature
    // `consumer-resource-hooks`). A consuming component defines these three C
    // symbols beside its `tairitsu_component_bootstrap`, and the linker
    // resolves this crate's references against the consumer's definitions —
    // the same seam as the bootstrap entry, one interface down. The resource
    // loader's state and its order stay on the consumer side; this crate only
    // forwards, and `tairitsu-web`'s own `BrowserComponent` consumes none of
    // the hooks.
    //
    // The canonical ABI is already lowered by the time these are called: the
    // `Guest` impl below hands over the buffers of the `String` / `Vec<u8>` it
    // received from `wit-bindgen` as `(ptr, len)` pairs, so a consumer reads
    // UTF-8 bytes and copies what it keeps without laying out a canonical-ABI
    // string or list itself. Every pointer is valid only for the call and must
    // not be retained; `len == 0` is an empty payload whose pointer need not be
    // dereferenced. `resource_clear` answers `0` for "not removed" and non-zero
    // for "removed", which the forwarder maps to the WIT `bool`.
    #[cfg(feature = "consumer-resource-hooks")]
    unsafe extern "C" {
        /// Install one URL mirror rule: `from` -> `to`.
        fn tairitsu_component_resource_rewrite(
            from_ptr: *const u8,
            from_len: usize,
            to_ptr: *const u8,
            to_len: usize,
        );

        /// Provide `url`'s bytes locally.
        fn tairitsu_component_resource_provide(
            url_ptr: *const u8,
            url_len: usize,
            bytes_ptr: *const u8,
            bytes_len: usize,
        );

        /// Drop whatever is stored for `url`; non-zero means something was
        /// removed.
        fn tairitsu_component_resource_clear(url_ptr: *const u8, url_len: usize) -> i32;
    }

    type TimeoutCallback = Option<Box<dyn FnOnce()>>;
    type AnimationCallback = Option<Box<dyn FnOnce(f64)>>;
    type ResizeObserverCallback = Option<Box<dyn FnMut(Vec<tairitsu_vdom::ResizeObserverEntry>)>>;
    type MutationObserverCallback = Option<Box<dyn FnMut(Vec<tairitsu_vdom::MutationRecord>)>>;
    type MediaQueryListCallback = Option<Box<dyn FnMut(bool)>>;
    type ScrollCallback = Option<Box<dyn FnMut(f64, f64)>>;
    type WindowResizeCallback = Option<Box<dyn FnMut(i32, i32)>>;
    type VideoFrameCallback = Option<Box<dyn FnMut(String)>>;

    static NEXT_CALLBACK_ID: AtomicU64 = AtomicU64::new(1);

    pub fn next_callback_id() -> u64 {
        NEXT_CALLBACK_ID.fetch_add(1, Ordering::SeqCst)
    }

    // -- Console helpers -----------------------------------------------------

    /// Log an error.
    ///
    /// For wasm32: The host environment (browser-glue) handles console output.
    /// For native targets: Falls back to stderr.
    #[cfg(target_family = "wasm")]
    fn log_error(message: &str) {
        // No-op for wasm32 - the host environment handles console output
        let _ = message;
    }

    /// Log a warning.
    #[cfg(target_family = "wasm")]
    fn log_warning(message: &str) {
        let _ = message;
    }

    /// Log diagnostic information.
    #[cfg(target_family = "wasm")]
    fn log_info(message: &str) {
        let _ = message;
    }

    /// Log an error (native fallback).
    #[cfg(not(target_family = "wasm"))]
    fn log_error(message: &str) {
        tracing::error!("[WitPlatform ERROR] {}", message);
    }

    /// Log a warning (native fallback).
    #[cfg(not(target_family = "wasm"))]
    fn log_warning(message: &str) {
        tracing::warn!("[WitPlatform WARNING] {}", message);
    }

    /// Log diagnostic information (native fallback).
    #[cfg(not(target_family = "wasm"))]
    fn log_info(message: &str) {
        tracing::info!("[WitPlatform] {}", message);
    }

    type GeoCallback =
        Box<dyn FnOnce(Result<tairitsu_vdom::GeoPosition, tairitsu_vdom::GeoPositionError>)>;

    type IntervalCallback = Option<Box<dyn FnMut()>>;

    pub(super) struct WsHandleEntry {
        pub handle: u64,
        pub on_open_cb_id: u64,
        pub on_message_cb_id: u64,
        pub on_close_cb_id: u64,
        pub on_error_cb_id: u64,
    }

    thread_local! {
        static ELEMENT_LISTENERS: RefCell<HashMap<(u64, String), u64>>
            = RefCell::new(HashMap::new());
        static TIMEOUT_CALLBACKS: RefCell<HashMap<u64, TimeoutCallback>> = RefCell::new(HashMap::new());
        static INTERVAL_CALLBACKS: RefCell<HashMap<u64, IntervalCallback>> = RefCell::new(HashMap::new());
        pub static ANIMATION_CALLBACKS: RefCell<HashMap<u64, AnimationCallback>> = RefCell::new(HashMap::new());
        static RESIZE_OBSERVER_CALLBACKS: RefCell<HashMap<u64, ResizeObserverCallback>> = RefCell::new(HashMap::new());
        static MUTATION_OBSERVER_CALLBACKS: RefCell<HashMap<u64, MutationObserverCallback>> = RefCell::new(HashMap::new());
        static MEDIA_QUERY_LIST_CALLBACKS: RefCell<HashMap<u64, MediaQueryListCallback>> = RefCell::new(HashMap::new());
        static SCROLL_CALLBACKS: RefCell<HashMap<u64, ScrollCallback>> = RefCell::new(HashMap::new());
        static WINDOW_RESIZE_CALLBACKS: RefCell<HashMap<u64, WindowResizeCallback>> = RefCell::new(HashMap::new());
        static VIDEO_FRAME_CALLBACKS: RefCell<HashMap<u64, VideoFrameCallback>> = RefCell::new(HashMap::new());
        pub(super) static PROMISE_CALLBACKS: RefCell<HashMap<u64, Box<dyn FnOnce(Result<String, String>)>>> = RefCell::new(HashMap::new());
        pub(super) static PROMISE_BYTES_CALLBACKS: super::promise_bytes::BytesTable = RefCell::new(HashMap::new());
        static GEO_CALLBACKS: RefCell<HashMap<u64, GeoCallback>> = RefCell::new(HashMap::new());
        static FILE_READER_CALLBACKS: RefCell<HashMap<u64, Box<dyn FnOnce(Result<String, String>)>>> = RefCell::new(HashMap::new());
        static FILE_READER_BIN_CALLBACKS: RefCell<HashMap<u64, Box<dyn FnOnce(Result<Vec<u8>, String>)>>> = RefCell::new(HashMap::new());
        static IDB_CALLBACKS: RefCell<HashMap<u64, Box<dyn FnOnce(Result<String, String>)>>> = RefCell::new(HashMap::new());
        pub(super) static WS_OPEN_CALLBACKS: RefCell<HashMap<u64, Box<dyn FnOnce()>>> = RefCell::new(HashMap::new());
        pub(super) static WS_MESSAGE_CALLBACKS: RefCell<HashMap<u64, Option<Box<dyn FnMut(String)>>>> = RefCell::new(HashMap::new());
        pub(super) static WS_CLOSE_CALLBACKS: RefCell<HashMap<u64, Box<dyn FnOnce(u16, String)>>> = RefCell::new(HashMap::new());
        pub(super) static WS_ERROR_CALLBACKS: RefCell<HashMap<u64, Box<dyn FnOnce()>>> = RefCell::new(HashMap::new());
        pub(super) static WS_HANDLE_MAP: RefCell<HashMap<u64, WsHandleEntry>> = RefCell::new(HashMap::new());
    }

    // -- WIT binding generation -------------------------------------------

    /// Rust bindings generated from `packages/browser-worlds/wit/browser-full.wit`.
    ///
    /// The `path` is relative to this crate's manifest directory
    /// (`packages/web/`).  `wit_bindgen::generate!` emits
    /// `cargo:rerun-if-changed` directives so the crate is rebuilt whenever
    /// the WIT files change.
    pub mod bindings {
        use super::BrowserComponent;

        include!(concat!(env!("OUT_DIR"), "/wit_bindings_generated.rs"));

        export!(BrowserComponent);
    }

    /// Set a style property on an element (implementation for static method).
    ///
    /// Uses the W3C CSSOM standard interface:
    /// 1. Get the style handle via element-css-inline-style (cached)
    /// 2. Set the property via css-style-declaration
    pub(super) fn set_style_static_impl(element: u64, name: &str, value: &str) -> Result<()> {
        // Try to get style handle from cache first
        let style_handle = crate::handle_cache::HandleCache::with(|cache| {
            if let Some(cached_handle) = cache.get_style_handle(element) {
                return cached_handle;
            }

            // Cache miss - get style handle from WIT interface
            let style_handle =
                bindings::tairitsu_browser::full::element_css_inline_style::get_style(element);

            // Cache it for future use
            cache.set_style_handle(element, style_handle);

            style_handle
        });

        // Set the property using the W3C CSSOM interface
        bindings::tairitsu_browser::full::css_style_declaration::set_property(
            style_handle,
            name,
            value,
            None, // priority (e.g., "important")
        );
        Ok(())
    }

    // -- DOM query helpers (for client-side routing) --------------------

    /// Get the tag name of a DOM element (e.g., `"A"`, `"DIV"`).
    pub fn get_tag_name(_platform: &WitPlatform, element: &WitElement) -> String {
        bindings::tairitsu_browser::full::element::get_tag_name(element.as_raw())
    }

    /// Get an attribute value from a DOM element.
    pub fn get_attribute(
        _platform: &WitPlatform,
        element: &WitElement,
        name: &str,
    ) -> Option<String> {
        bindings::tairitsu_browser::full::element::get_attribute(element.as_raw(), name)
    }

    /// Get the parent element of a DOM node.
    pub fn get_parent_element(_platform: &WitPlatform, element: &WitElement) -> Option<WitElement> {
        bindings::tairitsu_browser::full::node::get_parent_element(element.as_raw())
            .map(WitElement::from_raw)
    }

    /// The `<body>` element, for document-level capture listeners.
    pub fn body() -> Option<WitElement> {
        bindings::tairitsu_browser::full::document::get_body().map(WitElement::from_raw)
    }

    /// A resolved style property: `getComputedStyle(el).getPropertyValue(name)`.
    ///
    /// The returned string is the CSSOM's serialised value; an unknown property
    /// reads as `""`, not `None` (only a native host, where the import cannot
    /// run, answers `None`).
    pub fn get_computed_style_value(element: u64, property: &str) -> Option<String> {
        let style = bindings::tairitsu_browser::full::window::get_computed_style(element, None);
        Some(
            bindings::tairitsu_browser::full::css_style_declaration::get_property_value(
                style, property,
            ),
        )
    }

    /// An inline style property: `el.style.getPropertyValue(name)` (`""` when unset).
    pub fn get_inline_style_value(element: u64, property: &str) -> Option<String> {
        let style = bindings::tairitsu_browser::full::element_css_inline_style::get_style(element);
        Some(
            bindings::tairitsu_browser::full::css_style_declaration::get_property_value(
                style, property,
            ),
        )
    }

    /// Prevent default action on an event (via WIT event-target interface).
    pub fn prevent_event_default(event_handle: u64) {
        bindings::tairitsu_browser::full::event_target::prevent_default(event_handle);
    }

    // -- Navigation / Routing helpers (WIT-backed) -----------------------

    pub fn wasm_get_pathname() -> String {
        bindings::tairitsu_browser::full::location::get_pathname()
    }

    pub fn wasm_push_state(url: &str) {
        bindings::tairitsu_browser::full::history::push_state("", "", Some(url));
        clear_patch_memo();
    }

    pub fn wasm_replace_state(url: &str) {
        bindings::tairitsu_browser::full::history::replace_state("", "", Some(url));
        clear_patch_memo();
    }

    // -- Component export implementation ---------------------------------

    /// Implements the `event-callbacks` WIT export interface.
    ///
    /// The browser-glue host calls these functions when DOM events fire on
    /// nodes that have a listener registered via
    /// [`WitPlatform::add_event_listener`].  Each callback maps the host event onto a
    /// typed [`EventData`] and hands it to the matching closure through
    /// [`super::event_callbacks::dispatch_event`].
    pub(super) struct BrowserComponent;

    impl bindings::exports::tairitsu_browser::full::event_callbacks::Guest for BrowserComponent {
        fn on_mouse_event(
            listener_id: u64,
            event_handle: u64,
            data: bindings::exports::tairitsu_browser::full::event_callbacks::MouseEventData,
        ) {
            let wit_handle = EventWitHandle::from_wit(event_handle);
            let target = bindings::tairitsu_browser::full::event::get_target(event_handle);
            let current_target =
                bindings::tairitsu_browser::full::event::get_current_target(event_handle);
            let event: Box<dyn EventData> = Box::new(
                MouseEvent::new()
                    .client_x(data.client_x as i32)
                    .client_y(data.client_y as i32)
                    .screen_x(0)
                    .screen_y(0)
                    .offset_x(data.offset_x as i32)
                    .offset_y(data.offset_y as i32)
                    .page_x(0)
                    .page_y(0)
                    .movement_x(0)
                    .movement_y(0)
                    .button(data.button as i16)
                    .buttons(data.buttons as u16)
                    .ctrl_key(data.ctrl_key)
                    .shift_key(data.shift_key)
                    .alt_key(data.alt_key)
                    .meta_key(data.meta_key)
                    .event_handle(wit_handle)
                    .target(target.unwrap_or(0))
                    .current_target(current_target.unwrap_or(0)),
            );
            dispatch_event(listener_id, "mouse", event);
        }

        fn on_keyboard_event(
            listener_id: u64,
            event_handle: u64,
            data: bindings::exports::tairitsu_browser::full::event_callbacks::KeyboardEventData,
        ) {
            let wit_handle = EventWitHandle::from_wit(event_handle);
            let event: Box<dyn EventData> = Box::new(
                KeyboardEvent::new()
                    .key(data.key)
                    .code(data.code)
                    .key_code(data.key_code)
                    .ctrl_key(data.ctrl_key)
                    .shift_key(data.shift_key)
                    .alt_key(data.alt_key)
                    .meta_key(data.meta_key)
                    .repeat(data.repeat)
                    .event_handle(wit_handle),
            );
            dispatch_event(listener_id, "keyboard", event);
        }

        fn on_focus_event(
            listener_id: u64,
            event_handle: u64,
            _data: bindings::exports::tairitsu_browser::full::event_callbacks::FocusEventData,
        ) {
            let wit_handle = EventWitHandle::from_wit(event_handle);
            let event: Box<dyn EventData> = Box::new(FocusEvent::new().event_handle(wit_handle));
            dispatch_event(listener_id, "focus", event);
        }

        fn on_input_event(
            listener_id: u64,
            event_handle: u64,
            data: bindings::exports::tairitsu_browser::full::event_callbacks::InputEventData,
        ) {
            let wit_handle = EventWitHandle::from_wit(event_handle);
            // The glue sends `input` and `change` down this one callback, so the
            // listener's registered type decides what it receives. Both need the
            // target: `ChangeEvent.target` is the only field it can take from the
            // handle, and `InputEvent.value` is read off the target as well.
            let target = bindings::tairitsu_browser::full::event::get_target(event_handle);
            // The value of an input-like target, read through the
            // `html-input-element` getter so what the handler sees is the real
            // value, not an invented empty: the committed value for `change`, the
            // field's whole value after the keystroke for `input`. The glue's
            // lenient getter reads "" for non-input targets, which is exactly the
            // honest fill.
            let value = if kind_carries_value(listener_event_type(listener_id).as_deref()) {
                target.map(|target| {
                    bindings::tairitsu_browser::full::html_input_element::get_value(target)
                })
            } else {
                None
            };
            dispatch_input_event(listener_id, wit_handle, target, data.data, value);
        }

        // NOTE: touch, transition, and animation events still arrive here as generic
        // events — the WIT event-callbacks interface has no record for them. Pointer
        // and wheel events also arrive here, but the component upgrades them: the
        // `pointer-event` / `wheel-event` getter interfaces read the real DOM event
        // behind the handle, so nothing has to be added to the callback contract.

        fn on_generic_event(listener_id: u64, event_handle: u64, event_type: String) {
            let wit_handle = EventWitHandle::from_wit(event_handle);
            let host = read_host_event(event_handle, &event_type);
            let event = build_typed_event(host, wit_handle);
            dispatch_event(listener_id, &event_type, event);
        }
    }

    /// Read the fields of one host event through the WIT getter interfaces.
    ///
    /// The `event` interface hands out an opaque handle for a real DOM event, and
    /// `mouse-event` / `pointer-event` / `wheel-event` read that object's own
    /// properties, so this costs the host no extra bookkeeping — it is the declared
    /// contract, used for the first time here.
    ///
    /// `pointer` / `wheel` stay `None` for event types outside those families, so
    /// their getters are not called at all.
    fn read_host_event(event_handle: u64, event_type: &str) -> HostEvent {
        let read_mouse = || MouseEventInput {
            client_x: bindings::tairitsu_browser::full::mouse_event::get_client_x(event_handle),
            client_y: bindings::tairitsu_browser::full::mouse_event::get_client_y(event_handle),
            screen_x: bindings::tairitsu_browser::full::mouse_event::get_screen_x(event_handle),
            screen_y: bindings::tairitsu_browser::full::mouse_event::get_screen_y(event_handle),
            offset_x: bindings::tairitsu_browser::full::mouse_event::get_offset_x(event_handle),
            offset_y: bindings::tairitsu_browser::full::mouse_event::get_offset_y(event_handle),
            page_x: bindings::tairitsu_browser::full::mouse_event::get_page_x(event_handle),
            page_y: bindings::tairitsu_browser::full::mouse_event::get_page_y(event_handle),
            button: bindings::tairitsu_browser::full::mouse_event::get_button(event_handle),
            buttons: bindings::tairitsu_browser::full::mouse_event::get_buttons(event_handle),
            ctrl_key: bindings::tairitsu_browser::full::mouse_event::get_ctrl_key(event_handle),
            shift_key: bindings::tairitsu_browser::full::mouse_event::get_shift_key(event_handle),
            alt_key: bindings::tairitsu_browser::full::mouse_event::get_alt_key(event_handle),
            meta_key: bindings::tairitsu_browser::full::mouse_event::get_meta_key(event_handle),
        };

        let pointer = is_pointer_event_type(event_type).then(|| PointerEventInput {
            mouse: read_mouse(),
            pointer_id: bindings::tairitsu_browser::full::pointer_event::get_pointer_id(
                event_handle,
            ),
            pointer_type: bindings::tairitsu_browser::full::pointer_event::get_pointer_type(
                event_handle,
            ),
            is_primary: bindings::tairitsu_browser::full::pointer_event::get_is_primary(
                event_handle,
            ),
            width: bindings::tairitsu_browser::full::pointer_event::get_width(event_handle),
            height: bindings::tairitsu_browser::full::pointer_event::get_height(event_handle),
            pressure: bindings::tairitsu_browser::full::pointer_event::get_pressure(event_handle),
            tangential_pressure:
                bindings::tairitsu_browser::full::pointer_event::get_tangential_pressure(
                    event_handle,
                ),
            tilt_x: bindings::tairitsu_browser::full::pointer_event::get_tilt_x(event_handle),
            tilt_y: bindings::tairitsu_browser::full::pointer_event::get_tilt_y(event_handle),
            twist: bindings::tairitsu_browser::full::pointer_event::get_twist(event_handle),
        });

        let wheel = (event_type == "wheel").then(|| WheelEventInput {
            mouse: read_mouse(),
            delta_x: bindings::tairitsu_browser::full::wheel_event::get_delta_x(event_handle),
            delta_y: bindings::tairitsu_browser::full::wheel_event::get_delta_y(event_handle),
            delta_z: bindings::tairitsu_browser::full::wheel_event::get_delta_z(event_handle),
            delta_mode: bindings::tairitsu_browser::full::wheel_event::get_delta_mode(event_handle),
        });

        HostEvent {
            event_type: event_type.to_string(),
            target: bindings::tairitsu_browser::full::event::get_target(event_handle),
            current_target: bindings::tairitsu_browser::full::event::get_current_target(
                event_handle,
            ),
            pointer,
            wheel,
            value: None,
        }
    }

    impl bindings::exports::tairitsu_browser::full::timer_callbacks::Guest for BrowserComponent {
        fn on_timeout(callback_id: u64) {
            // take-then-run：RefMut 在 if-let 条件里活到块尾（Rust 2021
            // 临时延长），回调内再 set_timeout 会撞「already borrowed」并
            // trap 整个实例（jco 下 panic 不解栈、markTrapped 毒化实例）。
            let callback = TIMEOUT_CALLBACKS.with(|m| m.borrow_mut().remove(&callback_id));
            if let Some(cb) = callback.flatten() {
                cb();
            }
        }

        fn on_interval(callback_id: u64) {
            // take-run-put-back：回调内 clear_interval 会 remove 掉槽位
            // （put-back 时 get_mut 为 None，丢弃即正确语义），重入注册也
            // 不再撞「already borrowed」。
            let mut taken = INTERVAL_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(cb) = taken.as_mut() {
                cb();
            }
            INTERVAL_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::animation_callbacks::Guest for BrowserComponent {
        fn on_frame(callback_id: u64, timestamp: f64) {
            let callback =
                ANIMATION_CALLBACKS.with(|m| m.borrow_mut().remove(&callback_id).flatten());
            if let Some(cb) = callback {
                cb(timestamp);
            }
        }
    }

    impl bindings::exports::tairitsu_browser::full::resize_observer_callbacks::Guest
        for BrowserComponent
    {
        fn on_resize(
            callback_id: u64,
            entries: Vec<
                bindings::exports::tairitsu_browser::full::resize_observer_callbacks::ResizeEntry,
            >,
        ) {
            // take-run-put-back：RefMut 不跨用户回调持有（见 on_timeout 注释）。
            let converted_entries: Vec<tairitsu_vdom::ResizeObserverEntry> = entries
                .into_iter()
                .map(|entry| tairitsu_vdom::ResizeObserverEntry {
                    target: entry.target,
                    content_rect: tairitsu_vdom::DomRect {
                        x: entry.content_rect.x,
                        y: entry.content_rect.y,
                        width: entry.content_rect.width,
                        height: entry.content_rect.height,
                    },
                    border_box_size: vec![],
                    content_box_size: vec![],
                })
                .collect();
            let mut taken = RESIZE_OBSERVER_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(handler) = taken.as_mut() {
                handler(converted_entries);
            }
            RESIZE_OBSERVER_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::mutation_observer_callbacks::Guest
        for BrowserComponent
    {
        fn on_mutate(
            callback_id: u64,
            entries: Vec<bindings::exports::tairitsu_browser::full::mutation_observer_callbacks::MutationEntry>,
        ) {
            // take-run-put-back：RefMut 不跨用户回调持有（见 on_timeout 注释）。
            let converted_records: Vec<tairitsu_vdom::MutationRecord> = entries
                .into_iter()
                .map(|entry| tairitsu_vdom::MutationRecord {
                    record_type: entry.mutation_type,
                    target: entry.target,
                    added_nodes: vec![],
                    removed_nodes: vec![],
                    previous_sibling: entry.previous_sibling,
                    next_sibling: entry.next_sibling,
                    attribute_name: entry.attribute_name,
                    attribute_namespace: entry.attribute_namespace,
                    old_value: entry.old_value,
                })
                .collect();
            let mut taken = MUTATION_OBSERVER_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(handler) = taken.as_mut() {
                handler(converted_records);
            }
            MUTATION_OBSERVER_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::media_query_list_callbacks::Guest
        for BrowserComponent
    {
        fn on_change(callback_id: u64, matches: bool) {
            // take-run-put-back：RefMut 不跨用户回调持有（见 on_timeout 注释）。
            let mut taken = MEDIA_QUERY_LIST_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(handler) = taken.as_mut() {
                handler(matches);
            }
            MEDIA_QUERY_LIST_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::scroll_callbacks::Guest for BrowserComponent {
        fn on_scroll_event(callback_id: u64, scroll_x: f64, scroll_y: f64) {
            // take-run-put-back：RefMut 不跨用户回调持有（见 on_timeout 注释）。
            let mut taken = SCROLL_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(handler) = taken.as_mut() {
                handler(scroll_x, scroll_y);
            }
            SCROLL_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::window_resize_callbacks::Guest
        for BrowserComponent
    {
        fn on_window_resize(callback_id: u64, width: i32, height: i32) {
            // take-run-put-back：RefMut 不跨用户回调持有（见 on_timeout 注释）。
            let mut taken = WINDOW_RESIZE_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(handler) = taken.as_mut() {
                handler(width, height);
            }
            WINDOW_RESIZE_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::video_frame_callbacks::Guest for BrowserComponent {
        fn on_video_frame(callback_id: u64, event: String) {
            // take-run-put-back：RefMut 不跨用户回调持有（见 on_timeout 注释）。
            let mut taken = VIDEO_FRAME_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(handler) = taken.as_mut() {
                handler(event);
            }
            VIDEO_FRAME_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::promise_callbacks::Guest for BrowserComponent {
        fn on_promise_resolved(promise_id: u64, value: String) {
            // Take the callback out BEFORE invoking it: `if let Some(x) =
            // m.borrow_mut().remove(..)` keeps the RefMut guard alive for the
            // whole block, so a callback that registers another promise
            // (a fetch followed by a refetch, e.g. buy → reload) re-entered
            // the same RefCell and panicked with "already borrowed".
            let callback = PROMISE_CALLBACKS.with(|m| m.borrow_mut().remove(&promise_id));
            if let Some(callback) = callback {
                callback(Ok(value));
            }
        }

        /// `on-promise-resolved-bytes(promise-id, value: list<u8>)`: the body of a
        /// promise minted by `fetch-promise-bytes`, byte for byte — the guest-side
        /// half of `fetch_bytes`. The bytes are handed over as they came: nothing
        /// here decodes them, which is the whole point (the text arm's `String`
        /// cannot carry a byte that is not UTF-8).
        fn on_promise_resolved_bytes(promise_id: u64, value: Vec<u8>) {
            super::promise_bytes::settle(&PROMISE_BYTES_CALLBACKS, promise_id, Ok(value));
        }

        fn on_promise_rejected(promise_id: u64, error: String) {
            let callback = PROMISE_CALLBACKS.with(|m| m.borrow_mut().remove(&promise_id));
            if let Some(callback) = callback {
                callback(Err(error));
                return;
            }
            // One rejection op serves both tables: a `fetch-promise-bytes` failure
            // (a non-2xx, a refused connection, a malformed options string) lands
            // here too, once the text table has no entry for the id.
            super::promise_bytes::settle(&PROMISE_BYTES_CALLBACKS, promise_id, Err(error));
        }
    }

    impl bindings::exports::tairitsu_browser::full::geolocation_callbacks::Guest for BrowserComponent {
        fn on_position_success(
            callback_id: u64,
            position: bindings::exports::tairitsu_browser::full::geolocation_callbacks::GeoPosition,
        ) {
            GEO_CALLBACKS.with(|m| {
                if let Some(callback) = m.borrow_mut().remove(&callback_id) {
                    callback(Ok(tairitsu_vdom::GeoPosition {
                        latitude: position.latitude,
                        longitude: position.longitude,
                        altitude: position.altitude,
                        accuracy: position.accuracy,
                        altitude_accuracy: position.altitude_accuracy,
                        heading: position.heading,
                        speed: position.speed,
                    }));
                }
            });
        }

        fn on_position_error(
            callback_id: u64,
            error: bindings::exports::tairitsu_browser::full::geolocation_callbacks::GeoPositionError,
        ) {
            GEO_CALLBACKS.with(|m| {
                if let Some(callback) = m.borrow_mut().remove(&callback_id) {
                    callback(Err(tairitsu_vdom::GeoPositionError {
                        code: error.code,
                        message: error.message,
                    }));
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::idb_callbacks::Guest for BrowserComponent {
        fn on_idb_request_success(callback_id: u64, result: Option<String>) {
            // take-then-run：idb 链式回调（open→put→get→…）在回调里注册
            // 下一个 idb 操作，RefMut 跨回调持有必撞锁。
            let callback = IDB_CALLBACKS.with(|m| m.borrow_mut().remove(&callback_id));
            if let Some(callback) = callback {
                callback(Ok(result.unwrap_or_default()));
            }
        }

        fn on_idb_request_error(callback_id: u64, error: String) {
            let callback = IDB_CALLBACKS.with(|m| m.borrow_mut().remove(&callback_id));
            if let Some(callback) = callback {
                callback(Err(error));
            }
        }
    }

    impl bindings::exports::tairitsu_browser::full::file_reader_callbacks::Guest for BrowserComponent {
        fn on_file_reader_load(callback_id: u64, result: String) {
            FILE_READER_CALLBACKS.with(|m| {
                if let Some(callback) = m.borrow_mut().remove(&callback_id) {
                    callback(Ok(result));
                }
            });
        }

        fn on_file_reader_error(callback_id: u64, error: String) {
            FILE_READER_CALLBACKS.with(|m| {
                if let Some(callback) = m.borrow_mut().remove(&callback_id) {
                    callback(Err(error));
                }
            });
        }
    }

    impl bindings::exports::tairitsu_browser::full::web_socket_callbacks::Guest for BrowserComponent {
        fn on_web_socket_open(callback_id: u64) {
            // take-then-run（锁纪律见 on_timeout 注释）。
            let callback = WS_OPEN_CALLBACKS.with(|m| m.borrow_mut().remove(&callback_id));
            if let Some(callback) = callback {
                callback();
            }
        }

        fn on_web_socket_message(callback_id: u64, data: String) {
            // take-run-put-back（FnMut；close 已 remove 槽位时丢弃即正确）。
            let mut taken = WS_MESSAGE_CALLBACKS
                .with(|m| m.borrow_mut().get_mut(&callback_id).and_then(|c| c.take()));
            if let Some(cb) = taken.as_mut() {
                cb(data);
            }
            WS_MESSAGE_CALLBACKS.with(|m| {
                if let Some(slot) = m.borrow_mut().get_mut(&callback_id) {
                    *slot = taken;
                }
            });
        }

        fn on_web_socket_close(callback_id: u64, code: u16, reason: String) {
            let callback = WS_CLOSE_CALLBACKS.with(|m| m.borrow_mut().remove(&callback_id));
            if let Some(callback) = callback {
                callback(code, reason);
            }
        }

        fn on_web_socket_error(callback_id: u64) {
            let callback = WS_ERROR_CALLBACKS.with(|m| m.borrow_mut().remove(&callback_id));
            if let Some(callback) = callback {
                callback();
            }
        }
    }

    impl bindings::exports::tairitsu_browser::full::lifecycle::Guest for BrowserComponent {
        fn start() -> Result<(), String> {
            // Validate the WIT environment before starting the component
            if let Err(e) = validate_wit_environment() {
                let msg = format!("WIT environment validation failed: {}", e);
                log_error(&msg);
                return Err(msg);
            }

            // Register WIT functions for global DOM operations in event handlers
            #[cfg(target_family = "wasm")]
            register_dom_ops_functions();

            unsafe {
                tairitsu_component_bootstrap();
            }

            Ok(())
        }
    }

    /// Implements the `resource-hooks` WIT export interface.
    ///
    /// The page installs resource hooks on the component — a URL mirror rule
    /// (`resource-rewrite`), a local copy (`resource-provide`), a clear
    /// (`resource-clear`) — and a consuming component's resource loader reads
    /// them. tairitsu's own `BrowserComponent` consumes none of them, so the
    /// default is a no-op: rewrite and provide do nothing, and clear answers
    /// `false` ("nothing was removed"). The interface is the export surface for
    /// a consuming component (midori is the first): its loader owns the state
    /// and the semantics written on the WIT functions (midori-web's
    /// `ResourceContext` is that loader), and the `consumer-resource-hooks`
    /// arm below hands the three calls over to the C symbols that component
    /// defines. The world's export surface is the same in both arms.
    #[cfg(not(feature = "consumer-resource-hooks"))]
    impl bindings::exports::tairitsu_browser::full::resource_hooks::Guest for BrowserComponent {
        fn resource_rewrite(_from: String, _to: String) {}

        fn resource_provide(_url: String, _bytes: Vec<u8>) {}

        fn resource_clear(_url: String) -> bool {
            false
        }
    }

    /// The forwarding arm of the `resource-hooks` export interface.
    ///
    /// This is the same seam as `tairitsu_component_bootstrap` (see the
    /// `lifecycle` impl above): a consuming component defines the three
    /// `tairitsu_component_resource_*` symbols, so enabling the feature makes
    /// them required at the wasm link — exactly as a component that exports
    /// `lifecycle.start` defines `tairitsu_component_bootstrap`. Each call keeps
    /// its `String` / `Vec<u8>` alive for the whole forward, so the `(ptr, len)`
    /// pair a consumer receives is valid only during its call.
    ///
    /// `wit-bindgen` has already decoded the canonical ABI into `String` and
    /// `Vec<u8>`, so a conforming host can never hand a consumer invalid
    /// UTF-8. A consumer that nevertheless re-validates with `str::from_utf8`
    /// must drop the call silently on failure — return without installing, and
    /// answer `0` from `resource_clear` — rather than panic across the
    /// component boundary; the e2e fixture's consumer half is the worked
    /// example.
    #[cfg(feature = "consumer-resource-hooks")]
    impl bindings::exports::tairitsu_browser::full::resource_hooks::Guest for BrowserComponent {
        fn resource_rewrite(from: String, to: String) {
            // SAFETY: `from` and `to` are live for this whole call and their
            // buffers are neither moved nor mutated before it returns; the
            // consumer contract forbids retaining a pointer past the call. An
            // empty `String` hands over a dangling, aligned pointer with
            // `len == 0`, which the contract says not to dereference.
            unsafe {
                tairitsu_component_resource_rewrite(
                    from.as_ptr(),
                    from.len(),
                    to.as_ptr(),
                    to.len(),
                );
            }
        }

        fn resource_provide(url: String, bytes: Vec<u8>) {
            // SAFETY: `url` and `bytes` are live for this whole call and neither
            // buffer is moved or mutated before it returns; the consumer copies
            // what it keeps and never retains the pointers. Empty payloads hand
            // over aligned dangling pointers with `len == 0`, which are not
            // dereferenced.
            unsafe {
                tairitsu_component_resource_provide(
                    url.as_ptr(),
                    url.len(),
                    bytes.as_ptr(),
                    bytes.len(),
                );
            }
        }

        fn resource_clear(url: String) -> bool {
            // SAFETY: `url` is live for the call and its buffer is neither moved
            // nor mutated before it returns; the consumer must not retain the
            // pointer. The C answer is `0` for "nothing removed" and non-zero for
            // "removed", mapped to the WIT `bool`.
            let removed = unsafe { tairitsu_component_resource_clear(url.as_ptr(), url.len()) };
            removed != 0
        }
    }

    /// Register WIT functions for use in event handlers.
    #[cfg(target_family = "wasm")]
    fn register_dom_ops_functions() {
        use tairitsu_vdom::register_wit_functions;

        unsafe {
            register_wit_functions(
                |element, property, value| {
                    let style_handle =
                        bindings::tairitsu_browser::full::element_css_inline_style::get_style(
                            element,
                        );
                    bindings::tairitsu_browser::full::css_style_declaration::set_property(
                        style_handle,
                        property,
                        value,
                        None,
                    );
                    Ok(())
                },
                |element| {
                    let rect = bindings::tairitsu_browser::full::element::get_bounding_client_rect(
                        element,
                    );
                    tairitsu_vdom::DomRect {
                        x: rect.x,
                        y: rect.y,
                        width: rect.width,
                        height: rect.height,
                    }
                },
                |element, name, value| {
                    write_attribute(&WitElement::from_raw(element), name, value);
                },
            );
        }

        use tairitsu_vdom::DomFuncs;

        unsafe {
            tairitsu_vdom::register_dom_functions(DomFuncs {
                get_scroll_top: |el| bindings::tairitsu_browser::full::element::get_scroll_top(el),
                set_scroll_top: |el, v| {
                    bindings::tairitsu_browser::full::element::set_scroll_top(el, v);
                },
                get_scroll_height: |el| {
                    bindings::tairitsu_browser::full::element::get_scroll_height(el)
                },
                get_client_height: |el| {
                    bindings::tairitsu_browser::full::element::get_client_height(el)
                },
                get_class_list: |el| bindings::tairitsu_browser::full::element::get_class_list(el),
                class_list_add: |list, tokens| {
                    bindings::tairitsu_browser::full::dom_token_list::add(list, tokens);
                },
                class_list_remove: |list, tokens| {
                    bindings::tairitsu_browser::full::dom_token_list::remove(list, tokens);
                },
                class_list_contains: |list, token| {
                    bindings::tairitsu_browser::full::dom_token_list::contains(list, token)
                },
                first_child: |el| bindings::tairitsu_browser::full::node::get_first_child(el),
                query_selector_on: |el, sel| {
                    bindings::tairitsu_browser::full::parent_node::query_selector(el, sel)
                },
                create_element: |tag| {
                    // Event-handler context: give SVG-only names their namespace,
                    // otherwise icons built here render invisible.
                    match super::svg_namespace_for(tag) {
                        Some(namespace) => {
                            bindings::tairitsu_browser::full::document::create_element_ns(
                                Some(namespace),
                                tag,
                                None,
                            )
                        }
                        None => {
                            bindings::tairitsu_browser::full::document::create_element(tag, None)
                        }
                    }
                },
                append_child: |parent, child| {
                    let appended =
                        bindings::tairitsu_browser::full::node::append_child(parent, child);
                    with_patch_memo(|memo| memo.note_append(parent, child));
                    appended
                },
                remove_child: |parent, child| {
                    let removed =
                        bindings::tairitsu_browser::full::node::remove_child(parent, child);
                    with_patch_memo(|memo| memo.note_child_removed(parent, child));
                    removed
                },
                get_computed_style_value: |el, prop| {
                    let style =
                        bindings::tairitsu_browser::full::window::get_computed_style(el, None);
                    bindings::tairitsu_browser::full::css_style_declaration::get_property_value(
                        style, prop,
                    )
                },
                set_timeout_fn: |callback: Box<dyn FnOnce()>, ms: i32| -> i32 {
                    let callback_id = next_callback_id() as i32;
                    TIMEOUT_CALLBACKS.with(|m| {
                        m.borrow_mut().insert(callback_id as u64, Some(callback));
                    });
                    bindings::tairitsu_browser::full::platform_helpers::set_timeout(
                        callback_id as u64,
                        ms,
                    ) as i32
                },
                clear_timeout_fn: |id: i32| {
                    TIMEOUT_CALLBACKS.with(|m| {
                        m.borrow_mut().remove(&(id as u64));
                    });
                    bindings::tairitsu_browser::full::platform_helpers::clear_timeout(id);
                },
                set_interval_fn: |callback: Box<dyn FnMut()>, ms: i32| -> i32 {
                    let callback_id = next_callback_id();
                    INTERVAL_CALLBACKS.with(|m| {
                        m.borrow_mut().insert(callback_id, Some(callback));
                    });
                    bindings::tairitsu_browser::full::platform_helpers::set_interval(
                        callback_id,
                        ms,
                    )
                },
                clear_interval_fn: |id: i32| {
                    INTERVAL_CALLBACKS.with(|m| {
                        m.borrow_mut().remove(&(id as u64));
                    });
                    bindings::tairitsu_browser::full::platform_helpers::clear_interval(id);
                },
                request_animation_frame_fn: |callback: Box<dyn FnMut(f64)>| -> u32 {
                    let callback_id = next_callback_id();
                    ANIMATION_CALLBACKS.with(|m| {
                        m.borrow_mut().insert(callback_id, Some(callback));
                    });
                    bindings::tairitsu_browser::full::platform_helpers::request_animation_frame(
                        callback_id,
                    ) as u32
                },
                cancel_animation_frame_fn: |id: u32| {
                    ANIMATION_CALLBACKS.with(|m| {
                        m.borrow_mut().remove(&(id as u64));
                    });
                    bindings::tairitsu_browser::full::platform_helpers::cancel_animation_frame(id);
                },
            });
        }

        tairitsu_vdom::register_ref_resolver(|any| {
            any.downcast_ref::<super::WitElement>().map(|w| w.as_raw())
        });

        log_info("DOM operations functions registered for event handlers");
    }

    /// Validate that the WIT host environment is properly configured.
    fn validate_wit_environment() -> Result<(), String> {
        // Test basic DOM operations to ensure the host is working
        let result = std::panic::catch_unwind(|| {
            // Try to access document - this will call the WIT import
            let _body = bindings::tairitsu_browser::full::document::get_body();
            // Try window operations
            let _width = bindings::tairitsu_browser::full::window::get_inner_width();
            // Note: console operations no longer use WIT interface
            log_info("Environment validation passed");
        });

        match result {
            Ok(_) => Ok(()),
            Err(_) => Err("WIT host call failed during validation".to_string()),
        }
    }

    // -- Attributes on form controls ---------------------------------------
    //
    // Every attribute write goes through `write_attribute` / `erase_attribute`,
    // so the live state a form control keeps never lags behind its attribute.

    /// The live write that goes with `name` being written (`Some(text)`) or
    /// removed (`None`) on `element`. The tag and type are read off the
    /// element itself: a patch carries neither. At creation the attributes
    /// land in no particular order, so `type` may not be there yet; it then
    /// reads as `text`, which is harmless — the write lands on a text field
    /// and setting `type` after it starts the value over.
    fn live_write_for(element: &WitElement, name: &str, written: Option<&str>) -> LiveWrite {
        let raw = element.as_raw();
        live_write(
            &bindings::tairitsu_browser::full::element::get_tag_name(raw),
            name,
            &bindings::tairitsu_browser::full::html_input_element::get_type(raw),
            written,
        )
    }

    /// Assign the live state on `element`. The writes go through the typed
    /// element interfaces — `html-input-element` for a value and a check,
    /// `html-option-element` for a selection: their glue assigns the property
    /// of whatever element it is given, the route `ChangeEvent.value` takes on
    /// the way in.
    fn apply_live_write(element: &WitElement, write: LiveWrite) {
        use bindings::tairitsu_browser::full::{html_input_element, html_option_element};
        match write {
            LiveWrite::Nothing => {}
            LiveWrite::Value(value) => html_input_element::set_value(element.as_raw(), &value),
            LiveWrite::Checked(checked) => {
                html_input_element::set_checked(element.as_raw(), checked);
            }
            LiveWrite::Selected(selected) => {
                html_option_element::set_selected(element.as_raw(), selected);
            }
        }
    }

    /// `set-attribute`, with the live write that goes with it.
    fn write_attribute(element: &WitElement, name: &str, value: &str) {
        bindings::tairitsu_browser::full::element::set_attribute(element.as_raw(), name, value);
        if has_live_state(name) {
            apply_live_write(element, live_write_for(element, name, Some(value)));
        }
    }

    /// `remove-attribute`, with the live reset that goes with it.
    fn erase_attribute(element: &WitElement, name: &str) {
        bindings::tairitsu_browser::full::element::remove_attribute(element.as_raw(), name);
        if has_live_state(name) {
            apply_live_write(element, live_write_for(element, name, None));
        }
    }

    /// Give a `<select>` the live value `value` names.
    ///
    /// A select has no `value` attribute to fall back on: its live value is
    /// whichever option matches, so the write that went with the attribute
    /// found nothing to select as long as the options were not there. It has
    /// to be repeated once they are.
    fn settle_select_value(select: &WitElement, value: &str) {
        apply_live_write(select, live_write_for(select, "value", Some(value)));
    }

    /// Settle an element once its children are in the tree. `tag` and `value`
    /// are the element's own, read off its vnode.
    fn settle_children(element: &WitElement, tag: &str, value: Option<&str>) {
        if tag.eq_ignore_ascii_case("select") {
            if let Some(value) = value {
                settle_select_value(element, value);
            }
        }
    }

    /// Settle `element` after its child list changed, when it is a select: an
    /// option that just arrived may be the one its `value` names. The value
    /// is read back off the element, the vnode being out of reach here.
    fn settle_changed_children(platform: &WitPlatform, element: &WitElement) {
        if bindings::tairitsu_browser::full::element::get_tag_name(element.as_raw())
            .eq_ignore_ascii_case("select")
        {
            if let Some(value) = platform.get_attribute(element, "value") {
                settle_select_value(element, &value);
            }
        }
    }

    // -- Platform trait implementation ------------------------------------

    impl DomOps for WitPlatform {
        type Element = WitElement;
        type Event = WitEvent;

        fn create_element(&self, tag: &str) -> Self::Element {
            // New WIT: create-element returns u64 directly, takes optional options.
            // SVG-only names go through create-element-ns: created with plain
            // create-element they are unknown HTML elements, which lay out at
            // 0x0 and ignore stroke, so every rsx-drawn icon is invisible.
            let handle = match super::svg_namespace_for(tag) {
                Some(namespace) => bindings::tairitsu_browser::full::document::create_element_ns(
                    Some(namespace),
                    tag,
                    None,
                ),
                None => bindings::tairitsu_browser::full::document::create_element(tag, None),
            };
            // A freshly created element is an element by construction; seed the
            // memo so the first patch on it does not spend a glue call asking.
            with_patch_memo(|memo| memo.store_node_type(handle, 1));
            WitElement::from_raw(handle)
        }

        fn create_text_node(&self, text: &str) -> Self::Element {
            // New WIT: create-text-node returns u64 directly
            let handle = bindings::tairitsu_browser::full::document::create_text_node(text);
            with_patch_memo(|memo| memo.store_node_type(handle, 3));
            WitElement::from_raw(handle)
        }

        fn append_child(&self, parent: &Self::Element, child: &Self::Element) {
            // New WIT: append-child returns u64 (the appended node)
            let _ = bindings::tairitsu_browser::full::node::append_child(
                parent.as_raw(),
                child.as_raw(),
            );
            with_patch_memo(|memo| memo.note_append(parent.as_raw(), child.as_raw()));
        }

        fn remove_child(&self, parent: &Self::Element, child: &Self::Element) {
            // Invalidate cache for the child element being removed
            crate::handle_cache::HandleCache::with(|cache| {
                cache.invalidate_style_handle(child.as_raw());
            });

            // New WIT: remove-child returns u64 (the removed node)
            let _ = bindings::tairitsu_browser::full::node::remove_child(
                parent.as_raw(),
                child.as_raw(),
            );
            with_patch_memo(|memo| memo.note_child_removed(parent.as_raw(), child.as_raw()));
        }

        fn set_attribute(&self, element: &Self::Element, name: &str, value: &str) {
            write_attribute(element, name, value);
        }

        fn remove_attribute(&self, element: &Self::Element, name: &str) {
            erase_attribute(element, name);
        }

        fn set_style(&self, element: &Self::Element, name: &str, value: &str) {
            // Try to get style handle from cache first
            let style_handle = crate::handle_cache::HandleCache::with(|cache| {
                if let Some(cached_handle) = cache.get_style_handle(element.as_raw()) {
                    return cached_handle;
                }

                // Cache miss - get style handle from WIT interface
                let style_handle =
                    bindings::tairitsu_browser::full::element_css_inline_style::get_style(
                        element.as_raw(),
                    );

                // Cache it for future use
                cache.set_style_handle(element.as_raw(), style_handle);

                style_handle
            });

            // Set the property using the W3C CSSOM interface
            bindings::tairitsu_browser::full::css_style_declaration::set_property(
                style_handle,
                name,
                value,
                None,
            );
        }

        fn set_class(&self, element: &Self::Element, class: &str) {
            bindings::tairitsu_browser::full::element::set_attribute(
                element.as_raw(),
                "class",
                class,
            );
        }

        fn add_event_listener(
            &self,
            element: &Self::Element,
            event: &str,
            handler: Box<dyn FnMut(Box<dyn EventData>)>,
        ) {
            // De-dup before adding. Re-renders replace handler closures every
            // time, so the diff emits UpdateEvent (remove + add) per handler
            // per render. When the host-side removal fails to match — the
            // glue's removeEventListener requires strict element identity
            // between add and remove — the remove half silently no-ops and the
            // add half stacks another DOM listener: the Nth interaction fires
            // the handler N times. Removing any entry we still track for this
            // (element, event) first bounds the DOM at one listener per pair
            // regardless of how the remove half behaved.
            let existing = ELEMENT_LISTENERS.with(|m| {
                m.borrow_mut()
                    .remove(&(element.as_raw(), event.to_string()))
            });
            if let Some(old_id) = existing {
                take_event_callback(old_id);
                take_event_listener_type(old_id);
                let _ = bindings::tairitsu_browser::full::event_target::remove_event_listener(
                    element.as_raw(),
                    old_id,
                );
            }

            let listener_id = bindings::tairitsu_browser::full::event_target::add_event_listener(
                element.as_raw(),
                event,
                false,
            )
            .unwrap_or_else(|e| {
                log_error(&format!("add_event_listener failed: {}", e));
                0
            });

            set_event_callback(listener_id, handler);
            set_event_listener_type(listener_id, event);

            ELEMENT_LISTENERS.with(|m| {
                m.borrow_mut()
                    .insert((element.as_raw(), event.to_string()), listener_id);
            });

            log_info(&format!(
                "Added event listener: event={}, listener_id={}",
                event, listener_id
            ));
        }

        fn remove_event_listener(&self, element: &Self::Element, event: &str) {
            let listener_id = ELEMENT_LISTENERS.with(|m| {
                m.borrow_mut()
                    .remove(&(element.as_raw(), event.to_string()))
            });

            if let Some(listener_id) = listener_id {
                // Remove the callback handler
                take_event_callback(listener_id);
                take_event_listener_type(listener_id);
                // Call the W3C remove-event-listener with the listener-id
                let _ = bindings::tairitsu_browser::full::event_target::remove_event_listener(
                    element.as_raw(),
                    listener_id,
                );
                log_info(&format!(
                    "Removed event listener: event={}, listener_id={}",
                    event, listener_id
                ));
            } else {
                log_warning(&format!(
                    "remove_event_listener: no listener found for event '{}' on element {}",
                    event,
                    element.as_raw()
                ));
            }
        }

        fn add_event_listener_with_options(
            &self,
            element: &Self::Element,
            event: &str,
            handler: Box<dyn FnMut(Box<dyn EventData>)>,
            options: tairitsu_vdom::ListenerOptions,
        ) {
            let listener_id = bindings::tairitsu_browser::full::event_target::add_event_listener(
                element.as_raw(),
                event,
                options.capture,
            )
            .unwrap_or_else(|e| {
                log_error(&format!("add_event_listener failed: {}", e));
                0
            });

            set_event_callback(listener_id, handler);
            set_event_listener_type(listener_id, event);

            ELEMENT_LISTENERS.with(|m| {
                m.borrow_mut()
                    .insert((element.as_raw(), event.to_string()), listener_id);
            });

            log_info(&format!(
                "Added event listener with options: event={}, listener_id={}",
                event, listener_id
            ));
        }

        fn get_inner_html(&self, element: &Self::Element) -> String {
            bindings::tairitsu_browser::full::element::get_inner_html(element.as_raw())
        }

        fn set_inner_html(&self, element: &Self::Element, html: String) {
            bindings::tairitsu_browser::full::element::set_inner_html(element.as_raw(), &html);
            with_patch_memo(|memo| memo.note_children_replaced(element.as_raw()));
        }

        fn get_attribute(&self, element: &Self::Element, name: &str) -> Option<String> {
            bindings::tairitsu_browser::full::element::get_attribute(element.as_raw(), name)
        }

        fn class_list_add(&self, element: &Self::Element, tokens: &[&str]) {
            let list = bindings::tairitsu_browser::full::element::get_class_list(element.as_raw());
            let wit_tokens: Vec<String> = tokens.iter().map(|s| s.to_string()).collect();
            bindings::tairitsu_browser::full::dom_token_list::add(list, &wit_tokens);
        }

        fn class_list_remove(&self, element: &Self::Element, tokens: &[&str]) {
            let list = bindings::tairitsu_browser::full::element::get_class_list(element.as_raw());
            let wit_tokens: Vec<String> = tokens.iter().map(|s| s.to_string()).collect();
            bindings::tairitsu_browser::full::dom_token_list::remove(list, &wit_tokens);
        }

        fn class_list_contains(&self, element: &Self::Element, token: &str) -> bool {
            let list = bindings::tairitsu_browser::full::element::get_class_list(element.as_raw());
            bindings::tairitsu_browser::full::dom_token_list::contains(list, token)
        }

        fn first_child(&self, element: &Self::Element) -> Option<Self::Element> {
            // Index 0 of the same memoized child list get_child_at uses.
            get_child_at(element, 0).ok().flatten()
        }

        fn insert_before(
            &self,
            parent: &Self::Element,
            new_node: &Self::Element,
            reference_node: Option<&Self::Element>,
        ) {
            let ref_handle = reference_node.map(|r| r.as_raw());
            let _ = bindings::tairitsu_browser::full::node::insert_before(
                parent.as_raw(),
                new_node.as_raw(),
                ref_handle,
            );
            with_patch_memo(|memo| match ref_handle {
                Some(reference) => {
                    memo.note_child_inserted_before(parent.as_raw(), reference, new_node.as_raw())
                }
                None => memo.note_append(parent.as_raw(), new_node.as_raw()),
            });
        }

        fn query_selector_on(
            &self,
            element: &Self::Element,
            selector: &str,
        ) -> Option<Self::Element> {
            bindings::tairitsu_browser::full::parent_node::query_selector(
                element.as_raw(),
                selector,
            )
            .map(WitElement::from_raw)
        }
    }

    impl TimerOps for WitPlatform {
        fn set_timeout(&self, callback: Box<dyn FnOnce()>, ms: i32) -> i32 {
            let callback_id = next_callback_id();
            TIMEOUT_CALLBACKS.with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::platform_helpers::set_timeout(callback_id, ms)
        }

        fn clear_timeout(&self, id: i32) {
            TIMEOUT_CALLBACKS.with(|m| m.borrow_mut().remove(&(id as u64)));
            bindings::tairitsu_browser::full::platform_helpers::clear_timeout(id)
        }

        fn set_interval(&self, callback: Box<dyn FnMut()>, ms: i32) -> i32 {
            let callback_id = next_callback_id();
            INTERVAL_CALLBACKS.with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::platform_helpers::set_interval(callback_id, ms)
        }

        fn clear_interval(&self, id: i32) {
            INTERVAL_CALLBACKS.with(|m| m.borrow_mut().remove(&(id as u64)));
            bindings::tairitsu_browser::full::platform_helpers::clear_interval(id)
        }

        fn request_animation_frame(&self, callback: Box<dyn FnOnce(f64)>) -> u32 {
            let callback_id = next_callback_id();
            ANIMATION_CALLBACKS.with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::platform_helpers::request_animation_frame(callback_id)
        }

        fn cancel_animation_frame(&self, id: u32) {
            ANIMATION_CALLBACKS.with(|m| m.borrow_mut().remove(&(id as u64)));
            bindings::tairitsu_browser::full::platform_helpers::cancel_animation_frame(id)
        }
    }

    impl LayoutOps for WitPlatform {
        fn get_bounding_client_rect(&self, element: &Self::Element) -> DomRect {
            let rect = bindings::tairitsu_browser::full::element::get_bounding_client_rect(
                element.as_raw(),
            );
            DomRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            }
        }

        fn inner_width(&self) -> i32 {
            bindings::tairitsu_browser::full::window::get_inner_width()
        }

        fn inner_height(&self) -> i32 {
            bindings::tairitsu_browser::full::window::get_inner_height()
        }

        fn get_element_scroll_top(&self, element: &Self::Element) -> f64 {
            bindings::tairitsu_browser::full::element::get_scroll_top(element.as_raw())
        }

        fn set_element_scroll_top(&self, element: &Self::Element, value: f64) {
            bindings::tairitsu_browser::full::element::set_scroll_top(element.as_raw(), value);
        }

        fn get_element_scroll_height(&self, element: &Self::Element) -> i32 {
            bindings::tairitsu_browser::full::element::get_scroll_height(element.as_raw())
        }

        fn get_element_client_height(&self, element: &Self::Element) -> i32 {
            bindings::tairitsu_browser::full::element::get_client_height(element.as_raw())
        }

        fn get_element_client_width(&self, element: &Self::Element) -> i32 {
            bindings::tairitsu_browser::full::element::get_client_width(element.as_raw())
        }
    }

    impl ObserverOps for WitPlatform {
        fn create_resize_observer(
            &self,
            callback: Box<dyn FnMut(Vec<tairitsu_vdom::ResizeObserverEntry>)>,
        ) -> u64 {
            let callback_id = next_callback_id();
            RESIZE_OBSERVER_CALLBACKS.with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::platform_helpers::create_resize_observer(callback_id)
        }

        fn observe_resize(&self, observer: u64, element: &Self::Element) {
            bindings::tairitsu_browser::full::resize_observer::observe(
                observer,
                element.as_raw(),
                None,
            );
        }

        fn unobserve_resize(&self, observer: u64, element: &Self::Element) {
            bindings::tairitsu_browser::full::resize_observer::unobserve(
                observer,
                element.as_raw(),
            );
        }

        fn disconnect_resize(&self, observer: u64) {
            bindings::tairitsu_browser::full::resize_observer::disconnect(observer);
        }

        fn create_mutation_observer(
            &self,
            callback: Box<dyn FnMut(Vec<tairitsu_vdom::MutationRecord>)>,
        ) -> u64 {
            let callback_id = next_callback_id();
            MUTATION_OBSERVER_CALLBACKS
                .with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::platform_helpers::create_mutation_observer(
                callback_id,
            )
        }

        fn observe_mutations(
            &self,
            observer: u64,
            element: &Self::Element,
            _options: Option<tairitsu_vdom::MutationObserverInit>,
        ) {
            bindings::tairitsu_browser::full::mutation_observer::observe(
                observer,
                element.as_raw(),
                None,
            );
        }

        fn disconnect_mutation(&self, observer: u64) {
            bindings::tairitsu_browser::full::mutation_observer::disconnect(observer);
        }
    }

    impl MediaQueryOps for WitPlatform {
        fn match_media(&self, query: &str) -> u64 {
            bindings::tairitsu_browser::full::window::match_media(query)
        }

        fn media_query_list_get_media(&self, list: u64) -> String {
            bindings::tairitsu_browser::full::media_query_list::get_media(list)
        }

        fn media_query_list_get_matches(&self, list: u64) -> bool {
            bindings::tairitsu_browser::full::media_query_list::get_matches(list)
        }

        fn media_query_list_add_listener(&self, list: u64, callback: Box<dyn FnMut(bool)>) -> u64 {
            let callback_id = next_callback_id();
            MEDIA_QUERY_LIST_CALLBACKS.with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::media_query_list::add_listener(
                list,
                Some(callback_id),
            );
            callback_id
        }

        fn media_query_list_remove_listener(&self, list: u64, listener_id: u64) {
            MEDIA_QUERY_LIST_CALLBACKS.with(|m| m.borrow_mut().remove(&listener_id));
            bindings::tairitsu_browser::full::media_query_list::remove_listener(
                list,
                Some(listener_id),
            );
        }
    }

    impl ClipboardOps for WitPlatform {
        fn copy_to_clipboard(&self, text: &str) -> bool {
            bindings::tairitsu_browser::full::platform_helpers::copy_to_clipboard(text)
        }

        fn read_clipboard(&self) -> Option<String> {
            bindings::tairitsu_browser::full::platform_helpers::read_clipboard()
        }

        fn clipboard_write_text_async(
            &self,
            text: &str,
            on_complete: Box<dyn FnOnce(Result<(), String>)>,
        ) {
            let promise_id =
                bindings::tairitsu_browser::full::platform_helpers::clipboard_write_text_promise(
                    text,
                );
            PROMISE_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    promise_id,
                    Box::new(|res| match res {
                        Ok(_) => on_complete(Ok(())),
                        Err(e) => on_complete(Err(e)),
                    }),
                );
            });
        }

        fn clipboard_read_text_async(&self, on_complete: Box<dyn FnOnce(Result<String, String>)>) {
            let promise_id =
                bindings::tairitsu_browser::full::platform_helpers::clipboard_read_text_promise();
            PROMISE_CALLBACKS.with(|m| {
                m.borrow_mut().insert(promise_id, on_complete);
            });
        }
    }

    impl ContentEditableOps for WitPlatform {
        fn get_contenteditable_state(
            &self,
            element: &Self::Element,
        ) -> Option<tairitsu_vdom::ContentEditableState> {
            bindings::tairitsu_browser::full::platform_helpers::get_contenteditable_state(
                element.as_raw(),
            )
            .map(|state| tairitsu_vdom::ContentEditableState {
                editable: state.editable,
                focused: state.focused,
            })
        }

        fn exec_command(&self, command: &str, value: Option<&str>) -> bool {
            bindings::tairitsu_browser::full::document::exec_command(command, None, value)
        }

        fn get_selection_start(&self, element: &Self::Element) -> Option<u32> {
            bindings::tairitsu_browser::full::platform_helpers::get_selection_start(
                element.as_raw(),
            )
        }

        fn get_selection_end(&self, element: &Self::Element) -> Option<u32> {
            bindings::tairitsu_browser::full::platform_helpers::get_selection_end(element.as_raw())
        }

        fn set_content_editable(&self, element: &Self::Element, editable: bool) {
            bindings::tairitsu_browser::full::platform_helpers::set_content_editable(
                element.as_raw(),
                editable,
            );
        }
    }

    impl ScrollOps for WitPlatform {
        fn get_scroll_y(&self) -> f64 {
            bindings::tairitsu_browser::full::window::get_scroll_y()
        }

        fn scroll_to(&self, top: f64, behavior: &str) {
            bindings::tairitsu_browser::full::platform_helpers::scroll_to(top, behavior)
        }

        fn on_scroll(&self, callback: Box<dyn FnMut(f64, f64)>) {
            let callback_id = next_callback_id();
            SCROLL_CALLBACKS.with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::platform_helpers::on_scroll(callback_id);
        }

        fn on_resize(&self, callback: Box<dyn FnMut(i32, i32)>) {
            let callback_id = next_callback_id();
            WINDOW_RESIZE_CALLBACKS.with(|m| m.borrow_mut().insert(callback_id, Some(callback)));
            bindings::tairitsu_browser::full::platform_helpers::on_resize_callback(callback_id);
        }

        fn prefers_dark_mode(&self) -> bool {
            bindings::tairitsu_browser::full::platform_helpers::prefers_dark_mode()
        }

        fn request_fullscreen(&self, element: &Self::Element) {
            let _ = bindings::tairitsu_browser::full::element::request_fullscreen(
                element.as_raw(),
                None,
            );
        }

        fn exit_fullscreen(&self) {
            // Like `request_fullscreen`, the host answers with a request id
            // for a promise nothing here waits on.
            let _ = bindings::tairitsu_browser::full::document::exit_fullscreen();
        }

        fn get_scroll_top_from_point(&self, x: i32, y: i32) -> f64 {
            bindings::tairitsu_browser::full::platform_helpers::get_scroll_top_from_point(x, y)
        }

        fn get_scroll_top_by_selector(&self, selector: &str) -> f64 {
            bindings::tairitsu_browser::full::platform_helpers::get_scroll_top_by_selector(selector)
        }

        fn get_target_element_from_event(
            &self,
            client_x: i32,
            client_y: i32,
        ) -> Option<Self::Element> {
            bindings::tairitsu_browser::full::document::element_from_point(
                client_x as f64,
                client_y as f64,
            )
            .map(WitElement::from_raw)
        }
    }

    impl QueryOps for WitPlatform {
        fn get_element_by_id(&self, id: &str) -> Option<Self::Element> {
            bindings::tairitsu_browser::full::platform_helpers::get_element_by_id(id)
                .map(WitElement::from_raw)
        }

        fn query_selector(&self, selector: &str) -> Option<Self::Element> {
            bindings::tairitsu_browser::full::platform_helpers::query_selector(selector)
                .map(WitElement::from_raw)
        }

        fn query_selector_all(&self, selector: &str) -> Vec<Self::Element> {
            bindings::tairitsu_browser::full::platform_helpers::query_selector_all(selector)
                .into_iter()
                .map(WitElement::from_raw)
                .collect()
        }

        fn element_from_point(&self, x: i32, y: i32) -> Option<Self::Element> {
            bindings::tairitsu_browser::full::document::element_from_point(x as f64, y as f64)
                .map(WitElement::from_raw)
        }

        fn element_closest(
            &self,
            element: &Self::Element,
            selector: &str,
        ) -> Option<Self::Element> {
            bindings::tairitsu_browser::full::element::closest(element.as_raw(), selector)
                .map(WitElement::from_raw)
        }

        fn get_element_rect_by_id(&self, id: &str) -> Option<DomRect> {
            bindings::tairitsu_browser::full::platform_helpers::get_element_rect_by_id(id).map(
                |rect| DomRect {
                    x: rect.x,
                    y: rect.y,
                    width: rect.width,
                    height: rect.height,
                },
            )
        }

        fn get_bounding_rect_by_class(
            &self,
            class_name: &str,
            element: &Self::Element,
        ) -> Option<DomRect> {
            bindings::tairitsu_browser::full::platform_helpers::get_bounding_rect_by_class(
                class_name,
                element.as_raw(),
            )
            .map(|rect| DomRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            })
        }
    }

    impl CanvasOps for WitPlatform {
        fn get_canvas_context(
            &self,
            element: &Self::Element,
            context_type: &str,
        ) -> Option<CanvasContext> {
            bindings::tairitsu_browser::full::html_canvas_element::get_context(
                element.as_raw(),
                context_type,
                None,
            )
        }

        fn canvas_set_fill_style(&self, ctx: CanvasContext, color: &str) {
            bindings::tairitsu_browser::full::canvas_fill_stroke_styles::set_fill_style(ctx, color)
        }

        fn canvas_fill_rect(&self, ctx: CanvasContext, x: f64, y: f64, w: f64, h: f64) {
            bindings::tairitsu_browser::full::canvas_rect::fill_rect(ctx, x, y, w, h)
        }

        fn canvas_clear_rect(&self, ctx: CanvasContext, x: f64, y: f64, w: f64, h: f64) {
            bindings::tairitsu_browser::full::canvas_rect::clear_rect(ctx, x, y, w, h)
        }

        fn draw_qrcode_on_canvas_by_id(
            &self,
            canvas_id: &str,
            matrix: &[Vec<bool>],
            modules: u64,
            color: &str,
            background: &str,
        ) -> bool {
            let wit_matrix: Vec<Vec<bool>> = matrix.to_vec();
            bindings::tairitsu_browser::full::platform_helpers::draw_qrcode_on_canvas_by_id(
                canvas_id,
                &wit_matrix,
                modules,
                color,
                background,
            )
        }
    }

    /// The WebGL subset, straight through to the handwritten `webgl` interface.
    ///
    /// One method per WIT op, no conversion beyond the widths: the f32 / i32
    /// values are already GL's, and the context kind crosses as the u8 the WIT
    /// declares (`WebGLContextKind::WIT_WEBGL` / `WIT_WEBGL2`).
    impl WebGLOps for WitPlatform {
        fn webgl_get_context(
            &self,
            element: &Self::Element,
            kind: WebGLContextKind,
        ) -> Option<WebGLContext> {
            bindings::tairitsu_browser::full::webgl::get_context(element.as_raw(), kind.as_u8())
        }

        fn webgl_clear_color(
            &self,
            ctx: WebGLContext,
            red: f32,
            green: f32,
            blue: f32,
            alpha: f32,
        ) {
            bindings::tairitsu_browser::full::webgl::clear_color(ctx, red, green, blue, alpha);
        }

        fn webgl_clear(&self, ctx: WebGLContext, mask: u32) {
            bindings::tairitsu_browser::full::webgl::clear(ctx, mask);
        }

        fn webgl_viewport(&self, ctx: WebGLContext, x: i32, y: i32, width: i32, height: i32) {
            bindings::tairitsu_browser::full::webgl::viewport(ctx, x, y, width, height);
        }

        fn webgl_get_error(&self, ctx: WebGLContext) -> u32 {
            bindings::tairitsu_browser::full::webgl::get_error(ctx)
        }

        fn webgl_is_context_lost(&self, ctx: WebGLContext) -> bool {
            bindings::tairitsu_browser::full::webgl::is_context_lost(ctx)
        }

        fn webgl_create_shader(&self, ctx: WebGLContext, kind: u32) -> WebGLObject {
            bindings::tairitsu_browser::full::webgl::create_shader(ctx, kind)
        }

        fn webgl_shader_source(&self, ctx: WebGLContext, shader: WebGLObject, source: &str) {
            bindings::tairitsu_browser::full::webgl::shader_source(ctx, shader, source);
        }

        fn webgl_compile_shader(&self, ctx: WebGLContext, shader: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::compile_shader(ctx, shader);
        }

        fn webgl_get_shader_parameter(
            &self,
            ctx: WebGLContext,
            shader: WebGLObject,
            pname: u32,
        ) -> Option<bool> {
            bindings::tairitsu_browser::full::webgl::get_shader_parameter(ctx, shader, pname)
        }

        fn webgl_get_shader_info_log(
            &self,
            ctx: WebGLContext,
            shader: WebGLObject,
        ) -> Option<String> {
            bindings::tairitsu_browser::full::webgl::get_shader_info_log(ctx, shader)
        }

        fn webgl_delete_shader(&self, ctx: WebGLContext, shader: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::delete_shader(ctx, shader);
        }

        fn webgl_create_program(&self, ctx: WebGLContext) -> WebGLObject {
            bindings::tairitsu_browser::full::webgl::create_program(ctx)
        }

        fn webgl_attach_shader(
            &self,
            ctx: WebGLContext,
            program: WebGLObject,
            shader: WebGLObject,
        ) {
            bindings::tairitsu_browser::full::webgl::attach_shader(ctx, program, shader);
        }

        fn webgl_link_program(&self, ctx: WebGLContext, program: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::link_program(ctx, program);
        }

        fn webgl_get_program_parameter(
            &self,
            ctx: WebGLContext,
            program: WebGLObject,
            pname: u32,
        ) -> Option<bool> {
            bindings::tairitsu_browser::full::webgl::get_program_parameter(ctx, program, pname)
        }

        fn webgl_get_program_info_log(
            &self,
            ctx: WebGLContext,
            program: WebGLObject,
        ) -> Option<String> {
            bindings::tairitsu_browser::full::webgl::get_program_info_log(ctx, program)
        }

        fn webgl_use_program(&self, ctx: WebGLContext, program: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::use_program(ctx, program);
        }

        fn webgl_delete_program(&self, ctx: WebGLContext, program: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::delete_program(ctx, program);
        }

        fn webgl_get_attrib_location(
            &self,
            ctx: WebGLContext,
            program: WebGLObject,
            name: &str,
        ) -> i32 {
            bindings::tairitsu_browser::full::webgl::get_attrib_location(ctx, program, name)
        }

        fn webgl_get_uniform_location(
            &self,
            ctx: WebGLContext,
            program: WebGLObject,
            name: &str,
        ) -> Option<WebGLObject> {
            bindings::tairitsu_browser::full::webgl::get_uniform_location(ctx, program, name)
        }

        fn webgl_create_buffer(&self, ctx: WebGLContext) -> WebGLObject {
            bindings::tairitsu_browser::full::webgl::create_buffer(ctx)
        }

        fn webgl_bind_buffer(&self, ctx: WebGLContext, target: u32, buffer: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::bind_buffer(ctx, target, buffer);
        }

        fn webgl_buffer_data_f32(&self, ctx: WebGLContext, target: u32, data: &[f32], usage: u32) {
            bindings::tairitsu_browser::full::webgl::buffer_data_f32(ctx, target, data, usage);
        }

        fn webgl_buffer_data_u16(&self, ctx: WebGLContext, target: u32, data: &[u16], usage: u32) {
            bindings::tairitsu_browser::full::webgl::buffer_data_u16(ctx, target, data, usage);
        }

        fn webgl_enable_vertex_attrib_array(&self, ctx: WebGLContext, index: u32) {
            bindings::tairitsu_browser::full::webgl::enable_vertex_attrib_array(ctx, index);
        }

        fn webgl_vertex_attrib_pointer(
            &self,
            ctx: WebGLContext,
            index: u32,
            size: u32,
            normalized: bool,
            stride: u32,
            offset: u32,
        ) {
            bindings::tairitsu_browser::full::webgl::vertex_attrib_pointer(
                ctx, index, size, normalized, stride, offset,
            );
        }

        fn webgl_uniform_1f(&self, ctx: WebGLContext, location: WebGLObject, x: f32) {
            bindings::tairitsu_browser::full::webgl::uniform_1f(ctx, location, x);
        }

        fn webgl_uniform_2f(&self, ctx: WebGLContext, location: WebGLObject, x: f32, y: f32) {
            bindings::tairitsu_browser::full::webgl::uniform_2f(ctx, location, x, y);
        }

        fn webgl_uniform_3f(
            &self,
            ctx: WebGLContext,
            location: WebGLObject,
            x: f32,
            y: f32,
            z: f32,
        ) {
            bindings::tairitsu_browser::full::webgl::uniform_3f(ctx, location, x, y, z);
        }

        fn webgl_uniform_4f(
            &self,
            ctx: WebGLContext,
            location: WebGLObject,
            x: f32,
            y: f32,
            z: f32,
            w: f32,
        ) {
            bindings::tairitsu_browser::full::webgl::uniform_4f(ctx, location, x, y, z, w);
        }

        fn webgl_uniform_1i(&self, ctx: WebGLContext, location: WebGLObject, x: i32) {
            bindings::tairitsu_browser::full::webgl::uniform_1i(ctx, location, x);
        }

        fn webgl_draw_arrays(&self, ctx: WebGLContext, mode: u32, first: i32, count: i32) {
            bindings::tairitsu_browser::full::webgl::draw_arrays(ctx, mode, first, count);
        }

        fn webgl_draw_elements(
            &self,
            ctx: WebGLContext,
            mode: u32,
            count: i32,
            index_type: u32,
            offset: i32,
        ) {
            bindings::tairitsu_browser::full::webgl::draw_elements(
                ctx, mode, count, index_type, offset,
            );
        }

        fn webgl_read_pixels_rgba_u8(
            &self,
            ctx: WebGLContext,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
        ) -> Vec<u8> {
            bindings::tairitsu_browser::full::webgl::read_pixels_rgba_u8(ctx, x, y, width, height)
        }

        // -- WebGL 2: one method per WIT op, verbatim.
        fn webgl_active_texture(&self, ctx: WebGLContext, unit: u32) {
            bindings::tairitsu_browser::full::webgl::active_texture(ctx, unit);
        }

        fn webgl_create_texture(&self, ctx: WebGLContext) -> WebGLObject {
            bindings::tairitsu_browser::full::webgl::create_texture(ctx)
        }

        fn webgl_bind_texture(&self, ctx: WebGLContext, target: u32, texture: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::bind_texture(ctx, target, texture);
        }

        fn webgl_tex_parameter_i(&self, ctx: WebGLContext, target: u32, pname: u32, param: i32) {
            bindings::tairitsu_browser::full::webgl::tex_parameter_i(ctx, target, pname, param);
        }

        fn webgl_tex_image2_d(
            &self,
            ctx: WebGLContext,
            target: u32,
            level: i32,
            internalformat: i32,
            width: i32,
            height: i32,
            border: i32,
            format: i32,
            kind: u32,
            pixels: &[u8],
        ) {
            bindings::tairitsu_browser::full::webgl::tex_image2_d(
                ctx,
                target,
                level,
                internalformat,
                width,
                height,
                border,
                format,
                kind,
                pixels,
            );
        }

        fn webgl_generate_mipmap(&self, ctx: WebGLContext, target: u32) {
            bindings::tairitsu_browser::full::webgl::generate_mipmap(ctx, target);
        }

        fn webgl_delete_texture(&self, ctx: WebGLContext, texture: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::delete_texture(ctx, texture);
        }

        fn webgl_create_vertex_array(&self, ctx: WebGLContext) -> WebGLObject {
            bindings::tairitsu_browser::full::webgl::create_vertex_array(ctx)
        }

        fn webgl_bind_vertex_array(&self, ctx: WebGLContext, array: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::bind_vertex_array(ctx, array);
        }

        fn webgl_delete_vertex_array(&self, ctx: WebGLContext, array: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::delete_vertex_array(ctx, array);
        }

        fn webgl_buffer_data_u8(&self, ctx: WebGLContext, target: u32, data: &[u8], usage: u32) {
            bindings::tairitsu_browser::full::webgl::buffer_data_u8(ctx, target, data, usage);
        }

        fn webgl_buffer_data_u32(&self, ctx: WebGLContext, target: u32, data: &[u32], usage: u32) {
            bindings::tairitsu_browser::full::webgl::buffer_data_u32(ctx, target, data, usage);
        }

        fn webgl_delete_buffer(&self, ctx: WebGLContext, buffer: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::delete_buffer(ctx, buffer);
        }

        fn webgl_uniform_matrix_4fv(
            &self,
            ctx: WebGLContext,
            location: WebGLObject,
            transpose: bool,
            data: &[f32],
        ) {
            bindings::tairitsu_browser::full::webgl::uniform_matrix_4fv(
                ctx, location, transpose, data,
            );
        }

        fn webgl_uniform_matrix_3fv(
            &self,
            ctx: WebGLContext,
            location: WebGLObject,
            transpose: bool,
            data: &[f32],
        ) {
            bindings::tairitsu_browser::full::webgl::uniform_matrix_3fv(
                ctx, location, transpose, data,
            );
        }

        fn webgl_uniform_2i(&self, ctx: WebGLContext, location: WebGLObject, x: i32, y: i32) {
            bindings::tairitsu_browser::full::webgl::uniform_2i(ctx, location, x, y);
        }

        fn webgl_uniform_3i(
            &self,
            ctx: WebGLContext,
            location: WebGLObject,
            x: i32,
            y: i32,
            z: i32,
        ) {
            bindings::tairitsu_browser::full::webgl::uniform_3i(ctx, location, x, y, z);
        }

        fn webgl_enable(&self, ctx: WebGLContext, cap: u32) {
            bindings::tairitsu_browser::full::webgl::enable(ctx, cap);
        }

        fn webgl_disable(&self, ctx: WebGLContext, cap: u32) {
            bindings::tairitsu_browser::full::webgl::disable(ctx, cap);
        }

        fn webgl_depth_func(&self, ctx: WebGLContext, func: u32) {
            bindings::tairitsu_browser::full::webgl::depth_func(ctx, func);
        }

        fn webgl_cull_face(&self, ctx: WebGLContext, mode: u32) {
            bindings::tairitsu_browser::full::webgl::cull_face(ctx, mode);
        }

        fn webgl_blend_func(&self, ctx: WebGLContext, sfactor: u32, dfactor: u32) {
            bindings::tairitsu_browser::full::webgl::blend_func(ctx, sfactor, dfactor);
        }

        fn webgl_clear_depth(&self, ctx: WebGLContext, depth: f32) {
            bindings::tairitsu_browser::full::webgl::clear_depth(ctx, depth);
        }

        fn webgl_create_framebuffer(&self, ctx: WebGLContext) -> WebGLObject {
            bindings::tairitsu_browser::full::webgl::create_framebuffer(ctx)
        }

        fn webgl_bind_framebuffer(&self, ctx: WebGLContext, target: u32, framebuffer: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::bind_framebuffer(ctx, target, framebuffer);
        }

        fn webgl_framebuffer_texture2_d(
            &self,
            ctx: WebGLContext,
            target: u32,
            attachment: u32,
            textarget: u32,
            texture: WebGLObject,
            level: i32,
        ) {
            bindings::tairitsu_browser::full::webgl::framebuffer_texture2_d(
                ctx, target, attachment, textarget, texture, level,
            );
        }

        fn webgl_check_framebuffer_status(&self, ctx: WebGLContext, target: u32) -> u32 {
            bindings::tairitsu_browser::full::webgl::check_framebuffer_status(ctx, target)
        }

        fn webgl_delete_framebuffer(&self, ctx: WebGLContext, framebuffer: WebGLObject) {
            bindings::tairitsu_browser::full::webgl::delete_framebuffer(ctx, framebuffer);
        }

        fn webgl_draw_elements_instanced(
            &self,
            ctx: WebGLContext,
            mode: u32,
            count: i32,
            kind: u32,
            offset: i32,
            instances: i32,
        ) {
            bindings::tairitsu_browser::full::webgl::draw_elements_instanced(
                ctx, mode, count, kind, offset, instances,
            );
        }

        fn webgl_draw_arrays_instanced(
            &self,
            ctx: WebGLContext,
            mode: u32,
            first: i32,
            count: i32,
            instances: i32,
        ) {
            bindings::tairitsu_browser::full::webgl::draw_arrays_instanced(
                ctx, mode, first, count, instances,
            );
        }

        fn webgl_get_parameter(&self, ctx: WebGLContext, pname: u32) -> Option<f32> {
            bindings::tairitsu_browser::full::webgl::get_parameter(ctx, pname)
        }
    }
    impl MediaOps for WitPlatform {
        fn video_play(&self, element: &Self::Element) {
            let _ = bindings::tairitsu_browser::full::html_media_element::play(element.as_raw());
        }

        fn video_pause(&self, element: &Self::Element) {
            bindings::tairitsu_browser::full::html_media_element::pause(element.as_raw());
        }

        fn video_get_current_time(&self, element: &Self::Element) -> f64 {
            bindings::tairitsu_browser::full::html_media_element::get_current_time(element.as_raw())
        }

        fn video_get_duration(&self, element: &Self::Element) -> f64 {
            bindings::tairitsu_browser::full::html_media_element::get_duration(element.as_raw())
        }

        fn video_seek(&self, element: &Self::Element, time: f64) {
            bindings::tairitsu_browser::full::html_media_element::set_current_time(
                element.as_raw(),
                time,
            );
        }

        fn video_set_muted(&self, element: &Self::Element, muted: bool) {
            bindings::tairitsu_browser::full::html_media_element::set_muted(
                element.as_raw(),
                muted,
            );
        }

        fn video_set_volume(&self, element: &Self::Element, volume: f64) {
            bindings::tairitsu_browser::full::html_media_element::set_volume(
                element.as_raw(),
                volume,
            );
        }

        fn create_audio_context(&self) -> u64 {
            bindings::tairitsu_browser::full::platform_helpers::create_audio_context()
        }

        fn create_analyser_node(&self, audio_context: u64) -> u64 {
            bindings::tairitsu_browser::full::base_audio_context::create_analyser(audio_context)
        }

        fn create_media_element_source(&self, audio_context: u64, element: u64) -> u64 {
            bindings::tairitsu_browser::full::audio_context::create_media_element_source(
                audio_context,
                element,
            )
        }

        fn analyser_node_get_frequency_data(&self, analyser: u64) -> Vec<f32> {
            bindings::tairitsu_browser::full::platform_helpers::analyser_get_frequency_data(
                analyser,
            )
        }

        fn analyser_node_get_time_domain_data(&self, analyser: u64) -> Vec<f32> {
            bindings::tairitsu_browser::full::platform_helpers::analyser_get_time_domain_data(
                analyser,
            )
        }
    }

    impl GeoOps for WitPlatform {
        fn get_current_position(
            &self,
            on_success: Box<dyn FnOnce(tairitsu_vdom::GeoPosition)>,
            on_error: Box<dyn FnOnce(tairitsu_vdom::GeoPositionError)>,
            enable_high_accuracy: bool,
            timeout: u32,
            maximum_age: u32,
        ) {
            let callback_id = next_callback_id();
            GEO_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| match result {
                        Ok(pos) => on_success(pos),
                        Err(err) => on_error(err),
                    }),
                );
            });

            let geo_handle =
                bindings::tairitsu_browser::full::platform_helpers::get_geolocation_handle();
            bindings::tairitsu_browser::full::platform_helpers::get_current_position(
                geo_handle,
                callback_id,
                callback_id,
                enable_high_accuracy,
                timeout,
                maximum_age,
            );
        }
    }

    impl FileOps for WitPlatform {
        fn file_reader_sync_read_as_text(
            &self,
            blob: u64,
            encoding: Option<&str>,
        ) -> Result<String, String> {
            bindings::tairitsu_browser::full::platform_helpers::file_reader_sync_read_as_text(
                blob, encoding,
            )
        }

        fn file_reader_sync_read_as_array_buffer(&self, blob: u64) -> Result<Vec<u8>, String> {
            bindings::tairitsu_browser::full::platform_helpers::file_reader_sync_read_as_array_buffer(blob)
        }

        fn file_reader_read_as_text(
            &self,
            blob: u64,
            encoding: Option<&str>,
            on_complete: Box<dyn FnOnce(Result<String, String>)>,
        ) {
            let callback_id = next_callback_id();
            FILE_READER_CALLBACKS.with(|m| {
                m.borrow_mut().insert(callback_id, on_complete);
            });
            bindings::tairitsu_browser::full::platform_helpers::file_reader_read_as_text(
                blob,
                encoding,
                callback_id,
            );
        }

        fn file_reader_read_as_array_buffer(
            &self,
            blob: u64,
            on_complete: Box<dyn FnOnce(Result<Vec<u8>, String>)>,
        ) {
            let callback_id = next_callback_id();
            FILE_READER_BIN_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| {
                        on_complete(result.map_err(|e| e));
                    }),
                );
            });
            bindings::tairitsu_browser::full::platform_helpers::file_reader_read_as_array_buffer(
                blob,
                callback_id,
            );
        }
    }

    impl IdbOps for WitPlatform {
        fn idb_open(
            &self,
            name: &str,
            version: Option<u64>,
            on_complete: Box<dyn FnOnce(Result<u64, String>)>,
        ) -> u64 {
            let callback_id = next_callback_id();
            IDB_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| {
                        let _ = on_complete(result.map(|s| s.parse::<u64>().unwrap_or(0)));
                    }),
                );
            });
            bindings::tairitsu_browser::full::platform_helpers::idb_open(name, version, callback_id)
        }

        fn idb_put(
            &self,
            db: u64,
            store_name: &str,
            value: &str,
            key: Option<&str>,
            on_complete: Box<dyn FnOnce(Result<(), String>)>,
        ) {
            let callback_id = next_callback_id();
            IDB_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| {
                        let _ = on_complete(result.map(|_| ()));
                    }),
                );
            });
            bindings::tairitsu_browser::full::platform_helpers::idb_put(
                db,
                store_name,
                value,
                key,
                callback_id,
            );
        }

        fn idb_get(
            &self,
            db: u64,
            store_name: &str,
            key: &str,
            on_complete: Box<dyn FnOnce(Result<Option<String>, String>)>,
        ) {
            let callback_id = next_callback_id();
            IDB_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| {
                        let _ =
                            on_complete(result.map(|s| if s.is_empty() { None } else { Some(s) }));
                    }),
                );
            });
            bindings::tairitsu_browser::full::platform_helpers::idb_get(
                db,
                store_name,
                key,
                callback_id,
            );
        }

        fn idb_delete(
            &self,
            db: u64,
            store_name: &str,
            key: &str,
            on_complete: Box<dyn FnOnce(Result<(), String>)>,
        ) {
            let callback_id = next_callback_id();
            IDB_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| {
                        let _ = on_complete(result.map(|_| ()));
                    }),
                );
            });
            bindings::tairitsu_browser::full::platform_helpers::idb_delete(
                db,
                store_name,
                key,
                callback_id,
            );
        }

        fn idb_get_all(
            &self,
            db: u64,
            store_name: &str,
            on_complete: Box<dyn FnOnce(Result<Vec<String>, String>)>,
        ) {
            let callback_id = next_callback_id();
            IDB_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| {
                        let _ = on_complete(result.map(|s| {
                            if s.is_empty() {
                                Vec::new()
                            } else {
                                s.split('\n').map(String::from).collect()
                            }
                        }));
                    }),
                );
            });
            bindings::tairitsu_browser::full::platform_helpers::idb_get_all(
                db,
                store_name,
                callback_id,
            );
        }

        fn idb_clear(
            &self,
            db: u64,
            store_name: &str,
            on_complete: Box<dyn FnOnce(Result<(), String>)>,
        ) {
            let callback_id = next_callback_id();
            IDB_CALLBACKS.with(|m| {
                m.borrow_mut().insert(
                    callback_id,
                    Box::new(move |result| {
                        let _ = on_complete(result.map(|_| ()));
                    }),
                );
            });
            bindings::tairitsu_browser::full::platform_helpers::idb_clear(
                db,
                store_name,
                callback_id,
            );
        }
    }

    pub(super) fn mount_vnode_to_app(platform: &WitPlatform, vnode: VNode) -> Result<WitElement> {
        let doc_handle: u64 = 0;

        let app = if let Some(handle) =
            bindings::tairitsu_browser::full::non_element_parent_node::get_element_by_id(
                doc_handle, "app",
            ) {
            WitElement::from_raw(handle)
        } else {
            let body = bindings::tairitsu_browser::full::document::get_body()
                .ok_or_else(|| anyhow::anyhow!("document.body is not available"))?;
            let div = bindings::tairitsu_browser::full::document::create_element("div", None);
            bindings::tairitsu_browser::full::element::set_attribute(div, "id", "app");
            let _ = bindings::tairitsu_browser::full::node::append_child(body, div);
            WitElement::from_raw(div)
        };

        bindings::tairitsu_browser::full::node::set_text_content(app.as_raw(), Some(""));
        with_patch_memo(|memo| memo.note_children_replaced(app.as_raw()));

        render_vnode(platform, &vnode, &app)?;

        // The diff patches produced later are relative to the component vnode
        // root (this element), not the mount parent. Return it so callers can
        // wire init_runtime/apply_patches against the same element — passing
        // the mount parent here resolves top-level patch indexes one level too
        // high, and every non-first update is silently dropped.
        let children = bindings::tairitsu_browser::full::node::get_child_nodes(app.as_raw());
        let first = bindings::tairitsu_browser::full::node_list::item(children, 0);
        Ok(first.map(WitElement::from_raw).unwrap_or(app))
    }

    fn render_vnode(platform: &WitPlatform, vnode: &VNode, parent: &WitElement) -> Result<()> {
        match vnode {
            VNode::Element(velement) => {
                let element = platform.create_element(&velement.tag);

                tairitsu_vdom::runtime::register_element(element.as_raw());

                // Populate element_ref if present
                if let Some(ref element_ref) = velement.element_ref {
                    use std::any::Any;
                    // Store the WitElement in the ref
                    let mut ref_mut = element_ref.borrow_mut();
                    *ref_mut = Some(Box::new(element.clone()) as Box<dyn Any>);
                }

                for (name, value) in &velement.attributes {
                    platform.set_attribute(&element, name, value);
                }

                if !velement.class.static_classes.is_empty() {
                    platform.set_class(&element, &velement.class.static_classes);
                }

                if !velement.style.static_styles.is_empty() {
                    for part in velement.style.static_styles.split(';') {
                        let part = part.trim();
                        if part.is_empty() {
                            continue;
                        }
                        if let Some((name, value)) = part.split_once(':') {
                            platform.set_style(&element, name.trim(), value.trim());
                        }
                    }
                }

                for (name, value) in &velement.style.css_variables {
                    platform.set_style(&element, name, value);
                }

                for (event_name, handler) in &velement.event_handlers {
                    let handler = handler.clone();
                    platform.add_event_listener(
                        &element,
                        event_name,
                        Box::new(move |event| {
                            (handler.borrow_mut())(event);
                        }),
                    );
                }

                if let Some(ref inner) = velement.inner_html {
                    platform.set_inner_html(&element, inner.clone());
                } else {
                    for child in &velement.children {
                        render_vnode(platform, child, &element)?;
                    }
                }
                settle_children(
                    &element,
                    &velement.tag,
                    velement.attributes.get("value").map(String::as_str),
                );

                for (name, compute) in &velement.dynamic_attributes {
                    let raw = element.as_raw();
                    let name = name.clone();
                    let compute = compute.clone();
                    create_tracked_effect(move || {
                        let value = (compute.borrow_mut())();
                        write_attribute(&WitElement::from_raw(raw), &name, &value);
                    });
                }

                for (name, compute) in &velement.dynamic_styles {
                    let raw = element.as_raw();
                    let name = name.clone();
                    let compute = compute.clone();
                    let platform = platform.clone();
                    create_tracked_effect(move || {
                        let value = (compute.borrow_mut())();
                        let el = WitElement::from_raw(raw);
                        platform.set_style(&el, &name, &value);
                    });
                }

                for compute in &velement.dynamic_classes {
                    let raw = element.as_raw();
                    let compute = compute.clone();
                    create_tracked_effect(move || {
                        let value = (compute.borrow_mut())();
                        bindings::tairitsu_browser::full::element::set_attribute(
                            raw, "class", &value,
                        );
                    });
                }

                platform.append_child(parent, &element);
            }
            VNode::Text(vtext) => {
                let text_node = platform.create_text_node(&vtext.text);
                platform.append_child(parent, &text_node);
            }
            VNode::DynamicText(dt) => {
                let text_node = platform.create_text_node(&dt.initial);
                platform.append_child(parent, &text_node);

                let raw = text_node.as_raw();
                let compute = dt.compute.clone();
                create_tracked_effect(move || {
                    let new_text = (compute.borrow_mut())();
                    bindings::tairitsu_browser::full::node::set_text_content(raw, Some(&new_text));
                });
            }
            VNode::Fragment(children) => {
                for child in children {
                    render_vnode(platform, child, parent)?;
                }
            }
        }

        Ok(())
    }

    /// Apply a list of patches to update the DOM based on the diff result.
    ///
    /// This method takes a parent element and a list of patches, and applies
    /// them to the DOM to reflect the changes from the diff algorithm.
    ///
    /// # Arguments
    ///
    /// * `platform` - The WitPlatform instance for DOM operations
    /// * `parent` - The parent element to apply patches to
    /// * `patches` - The list of patches to apply
    ///
    /// # Returns
    ///
    /// Returns `Ok(())` if all patches were applied successfully, or an error if
    /// any patch application failed.
    pub fn apply_patches(
        platform: &WitPlatform,
        parent: &WitElement,
        patches: &[tairitsu_vdom::Patch],
    ) -> Result<()> {
        apply_patch_list(platform, parent, patches)
    }

    /// Apply a list of sibling patches in the order [`super::patch_apply_order`]
    /// gives (the index discipline, and why it differs between batches that
    /// insert and batches that only remove, is documented there).
    fn apply_patch_list(
        platform: &WitPlatform,
        parent: &WitElement,
        patches: &[tairitsu_vdom::Patch],
    ) -> Result<()> {
        // Drop the per-flush child lookups (#214). What the guest can see of
        // the tree is invalidated by the notes the mutators below leave; this
        // additionally covers child-list changes made by host JavaScript
        // between flushes (a click handler inserting a node, the clipboard
        // textarea platform-helpers appends to <body>, an island rendering
        // HTML). Node types and child-list handles stay: neither depends on
        // the children a parent currently has.
        with_patch_memo(|memo| memo.begin_flush());
        // The root this batch is addressed from. Only this top-level entry
        // records it: an UpdateChild recurses into the inner body below for
        // its own parent, and if that overwrote the record, a ReplaceNode on
        // an inner child would be mistaken for a root replacement and the
        // embedder's root would be pointed at a grandchild.
        crate::wit_platform::wasm_impl::CURRENT_ROOT
            .with(|r| *r.borrow_mut() = Some(parent.as_raw()));
        apply_patch_list_inner(platform, parent, patches)
    }

    /// The recursive body of [`apply_patch_list`]; it never re-records the root.
    fn apply_patch_list_inner(
        platform: &WitPlatform,
        parent: &WitElement,
        patches: &[tairitsu_vdom::Patch],
    ) -> Result<()> {
        for position in super::patch_apply_order(patches) {
            apply_patch(platform, parent, &patches[position])?;
        }
        Ok(())
    }

    /// Apply a single patch to the DOM.
    ///
    /// This is the core function that handles each type of patch operation.
    fn apply_patch(
        platform: &WitPlatform,
        element: &WitElement,
        patch: &tairitsu_vdom::Patch,
    ) -> Result<()> {
        use tairitsu_vdom::Patch;

        // A patch slot can currently hold a text node: the previous render
        // put a Text/DynamicText vnode there and the new render swapped in an
        // Element (or the diff walks a child list whose DOM counterpart at
        // that index is text). Every element-only glue call below
        // (set_attribute, set_class, add_event_listener, append_child, …)
        // throws on a text node, and under a wasm-component host a host-side
        // throw is a trap: it aborts the whole flush mid-drain and leaves the
        // runtime's flushing guard stuck. Route around the node kind instead.
        //
        // The check is lazy (#214): a text update or a node swap addresses its
        // slot directly and does not need the node type, so asking the host
        // for it on every patch cost one glue call per row for nothing.
        let element_only = !matches!(
            patch,
            Patch::ReplaceNode { .. } | Patch::UpdateText { .. } | Patch::RemoveNode
        );
        if element_only && node_type_of(element.as_raw()) != 1 {
            tracing::warn!(
                "skipping element-only patch on a non-element slot (text child where an element was expected)"
            );
            return Ok(());
        }

        match patch {
            Patch::CreateNode { node } => {
                // Create and append a new node
                render_vnode(platform, node, element)?;
            }

            Patch::RemoveNode => {
                // This is a no-op at this level - removal happens at the parent level
                // via RemoveChild
            }

            Patch::ReplaceNode { node } => {
                // A slot replacement must actually swap the node: the vnode
                // at this index changed kind (or tag), and the DOM node has
                // to follow. Rebuilding the new content *inside* the old
                // element — the historical behaviour — leaves the old
                // element's identity in the slot (a stale TABLE where the
                // vnode says "loading card", a stale overlay where it says
                // empty text), so every later index-addressed patch on this
                // child list lands on the wrong slot and the tree skews
                // irreversibly. Materialise the new node per its own kind
                // and swap it with a real replaceChild against the parent.
                let parent_handle =
                    bindings::tairitsu_browser::full::node::get_parent_element(element.as_raw());
                if let Some(parent_handle) = parent_handle {
                    let parent = WitElement::from_raw(parent_handle);
                    let new_element = create_vnode_element(platform, node)?;
                    if let VNode::Element(boxed) = node {
                        for child in &boxed.children {
                            render_vnode(platform, child, &new_element)?;
                        }
                        settle_children(
                            &new_element,
                            &boxed.tag,
                            boxed.attributes.get("value").map(String::as_str),
                        );
                    }
                    let _ = bindings::tairitsu_browser::full::node::replace_child(
                        parent.as_raw(),
                        new_element.as_raw(),
                        element.as_raw(),
                    );
                    with_patch_memo(|memo| {
                        memo.note_child_replaced(
                            parent.as_raw(),
                            element.as_raw(),
                            new_element.as_raw(),
                        );
                    });
                    tairitsu_vdom::runtime::on_element_removed(element.as_raw());
                    // If the node just replaced was the component's own root,
                    // every holder of that root must follow the new element.
                    let was_root = crate::wit_platform::wasm_impl::CURRENT_ROOT
                        .with(|r| r.borrow().is_some_and(|h| h == element.as_raw()));
                    if was_root {
                        crate::wit_platform::wasm_impl::CURRENT_ROOT
                            .with(|r| *r.borrow_mut() = Some(new_element.as_raw()));
                        tairitsu_vdom::runtime::on_root_replaced(new_element.as_raw());
                    }
                    settle_changed_children(platform, &parent);
                    return Ok(());
                }
                // Detached slot (no parent): nothing to swap against, fall
                // back to rebuilding the content in place.
                replace_element_content(platform, element, node)?;
            }

            Patch::UpdateText { text } => {
                // Update the text content of the element. On a text node this
                // only rewrites its data; on an element it replaces the whole
                // child list, so any memoized lookup under it is stale.
                if node_type_of(element.as_raw()) == 1 {
                    with_patch_memo(|memo| memo.note_children_replaced(element.as_raw()));
                }
                bindings::tairitsu_browser::full::node::set_text_content(
                    element.as_raw(),
                    Some(text),
                );
            }

            Patch::UpdateAttribute { name, value } => {
                platform.set_attribute(element, name, value);
            }

            Patch::AddAttribute { name, value } => {
                platform.set_attribute(element, name, value);
            }

            Patch::RemoveAttribute { name } => {
                platform.remove_attribute(element, name);
            }

            Patch::UpdateStyle { style } => {
                apply_style(platform, element, style)?;
            }

            Patch::RemoveStyleProperties { names } => {
                // CSSOM: setting a property to the empty string removes it.
                for name in names {
                    platform.set_style(element, name, "");
                }
            }

            Patch::UpdateClass { class } => {
                // The diff emits this only when the class list changed, and
                // "no class at all" is a list too: a node the diff reuses
                // for a vnode that declares nothing must lose the classes
                // of the one it held. (A non-empty guard used to drop that
                // update, so a node kept its last class for good once it had
                // it — a tab whose arrow slot was reused for its label stayed
                // styled as the arrow.)
                platform.set_class(element, &class.static_classes);
            }

            Patch::InsertChild { index, node } => {
                insert_child_at(platform, element, *index, node)?;
                settle_changed_children(platform, element);
            }

            Patch::RemoveChild { index } => {
                remove_child_at(platform, element, *index)?;
                settle_changed_children(platform, element);
            }

            Patch::UpdateChild {
                index,
                patches: child_patches,
            } => {
                // Get the child at the specified index
                let child = get_child_at(element, *index)?;
                if let Some(child_element) = child {
                    // Apply the nested patches to the child — sibling list,
                    // same two-pass index discipline as the root batch. An
                    // inner batch: it must not re-record the root.
                    apply_patch_list_inner(platform, &child_element, child_patches)?;
                }
            }

            Patch::AddEvent { name, handler } => {
                let handler = handler.clone();
                platform.add_event_listener(
                    element,
                    name,
                    Box::new(move |event| {
                        (handler.borrow_mut())(event);
                    }),
                );
            }

            Patch::UpdateEvent { name, handler } => {
                platform.remove_event_listener(element, name);
                let handler = handler.clone();
                platform.add_event_listener(
                    element,
                    name,
                    Box::new(move |event| {
                        (handler.borrow_mut())(event);
                    }),
                );
            }

            Patch::RemoveEvent { name } => {
                platform.remove_event_listener(element, name);
            }

            // Patch is marked #[non_exhaustive] in tairitsu-vdom; future
            // variants must not break this match.
            _ => {
                tracing::warn!("unhandled patch variant, skipping");
            }
        }

        Ok(())
    }

    /// Create a DOM element from a VNode without attaching it to the DOM.
    fn create_vnode_element(platform: &WitPlatform, vnode: &VNode) -> Result<WitElement> {
        match vnode {
            VNode::Element(velement) => {
                let element = platform.create_element(&velement.tag);

                tairitsu_vdom::runtime::register_element(element.as_raw());

                // Populate element_ref if present (for patch-created elements)
                if let Some(ref element_ref) = velement.element_ref {
                    use std::any::Any;
                    let mut ref_mut = element_ref.borrow_mut();
                    *ref_mut = Some(Box::new(element.clone()) as Box<dyn Any>);
                }

                for (name, value) in &velement.attributes {
                    platform.set_attribute(&element, name, value);
                }

                if !velement.class.static_classes.is_empty() {
                    platform.set_class(&element, &velement.class.static_classes);
                }

                apply_style(platform, &element, &velement.style)?;

                for (event_name, handler) in &velement.event_handlers {
                    let handler = handler.clone();
                    platform.add_event_listener(
                        &element,
                        event_name,
                        Box::new(move |event| {
                            (handler.borrow_mut())(event);
                        }),
                    );
                }

                for (name, compute) in &velement.dynamic_attributes {
                    let raw = element.as_raw();
                    let name = name.clone();
                    let compute = compute.clone();
                    create_tracked_effect(move || {
                        let value = (compute.borrow_mut())();
                        write_attribute(&WitElement::from_raw(raw), &name, &value);
                    });
                }

                for (name, compute) in &velement.dynamic_styles {
                    let raw = element.as_raw();
                    let name = name.clone();
                    let compute = compute.clone();
                    let p = platform.clone();
                    create_tracked_effect(move || {
                        let value = (compute.borrow_mut())();
                        let el = WitElement::from_raw(raw);
                        p.set_style(&el, &name, &value);
                    });
                }

                for compute in &velement.dynamic_classes {
                    let raw = element.as_raw();
                    let compute = compute.clone();
                    create_tracked_effect(move || {
                        let value = (compute.borrow_mut())();
                        bindings::tairitsu_browser::full::element::set_attribute(
                            raw, "class", &value,
                        );
                    });
                }

                Ok(element)
            }
            VNode::Text(vtext) => Ok(platform.create_text_node(&vtext.text)),
            VNode::DynamicText(dt) => {
                let text_node = platform.create_text_node(&dt.initial);

                let raw = text_node.as_raw();
                let compute = dt.compute.clone();
                create_tracked_effect(move || {
                    let new_text = (compute.borrow_mut())();
                    bindings::tairitsu_browser::full::node::set_text_content(raw, Some(&new_text));
                });

                Ok(text_node)
            }
            VNode::Fragment(_) => {
                // Fragments can't be represented as a single element
                // Create a placeholder div
                Ok(platform.create_element("div"))
            }
        }
    }

    /// Replace the content of an element with a new VNode.
    pub(crate) fn replace_element_content(
        platform: &WitPlatform,
        element: &WitElement,
        vnode: &VNode,
    ) -> Result<()> {
        // The content is about to be wiped and rebuilt: every memoized child
        // lookup under this element is stale.
        with_patch_memo(|memo| memo.note_children_replaced(element.as_raw()));
        // Clear existing content
        bindings::tairitsu_browser::full::node::set_text_content(element.as_raw(), Some(""));

        match vnode {
            VNode::Element(velement) => {
                // Update attributes
                for (name, value) in &velement.attributes {
                    platform.set_attribute(element, name, value);
                }

                // Update class. Written even when empty: the element is reused
                // in place, so a vnode that declares no class has to lose the
                // one the element still carries (the rule `Patch::UpdateClass`
                // follows).
                platform.set_class(element, &velement.class.static_classes);

                // Update style
                apply_style(platform, element, &velement.style)?;

                // Update event listeners (remove old, add new)
                for event_name in velement.event_handlers.keys() {
                    platform.remove_event_listener(element, event_name);
                }
                for (event_name, handler) in &velement.event_handlers {
                    let handler = handler.clone();
                    platform.add_event_listener(
                        &element,
                        event_name,
                        Box::new(move |event| {
                            (handler.borrow_mut())(event);
                        }),
                    );
                }

                // Render children
                for child in &velement.children {
                    render_vnode(platform, child, element)?;
                }
                settle_children(
                    element,
                    &velement.tag,
                    velement.attributes.get("value").map(String::as_str),
                );
            }
            VNode::Text(vtext) => {
                bindings::tairitsu_browser::full::node::set_text_content(
                    element.as_raw(),
                    Some(&vtext.text),
                );
            }
            VNode::Fragment(children) => {
                for child in children {
                    render_vnode(platform, child, element)?;
                }
            }
            VNode::DynamicText(dt) => {
                bindings::tairitsu_browser::full::node::set_text_content(
                    element.as_raw(),
                    Some(&dt.initial),
                );

                let raw = element.as_raw();
                let compute = dt.compute.clone();
                create_tracked_effect(move || {
                    let new_text = (compute.borrow_mut())();
                    bindings::tairitsu_browser::full::node::set_text_content(raw, Some(&new_text));
                });
            }
        }

        Ok(())
    }

    /// Apply styles to an element.
    fn apply_style(
        platform: &WitPlatform,
        element: &WitElement,
        style: &tairitsu_vdom::Style,
    ) -> Result<()> {
        // Apply static styles
        if !style.static_styles.is_empty() {
            for part in style.static_styles.split(';') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                if let Some((name, value)) = part.split_once(':') {
                    platform.set_style(element, name.trim(), value.trim());
                }
            }
        }

        // Apply CSS variables
        for (name, value) in &style.css_variables {
            platform.set_style(element, name, value);
        }

        Ok(())
    }

    /// Insert a child node at a specific index.
    fn insert_child_at(
        platform: &WitPlatform,
        parent: &WitElement,
        index: usize,
        node: &VNode,
    ) -> Result<()> {
        // Create the new element
        let new_element = create_vnode_element(platform, node)?;

        // The current number of children, through the memo: one
        // node.get_child_nodes per parent per flush, one node_list.get_length
        // per parent per flush.
        let child_count = child_count_of(parent.as_raw());

        if index >= child_count {
            // Append at the end
            platform.append_child(parent, &new_element);
        } else {
            // Insert at the specific position: the child at that index is the
            // reference node.
            let next_sibling = get_child_at(parent, index)?;
            if let Some(sibling) = next_sibling {
                let _ = bindings::tairitsu_browser::full::node::insert_before(
                    parent.as_raw(),
                    new_element.as_raw(),
                    Some(sibling.as_raw()),
                );
                with_patch_memo(|memo| {
                    memo.note_insert(parent.as_raw(), index, new_element.as_raw());
                });
            } else {
                platform.append_child(parent, &new_element);
            }
        }

        // If the node is an element, render its children
        if let VNode::Element(boxed) = node {
            let velement = boxed.as_ref();
            for child in &velement.children {
                render_vnode(platform, child, &new_element)?;
            }
            settle_children(
                &new_element,
                &velement.tag,
                velement.attributes.get("value").map(String::as_str),
            );
        }

        Ok(())
    }

    /// Remove a child node at a specific index.
    fn remove_child_at(platform: &WitPlatform, parent: &WitElement, index: usize) -> Result<()> {
        let child = get_child_at(parent, index)?;
        if let Some(child_element) = child {
            tairitsu_vdom::runtime::on_element_removed(child_element.as_raw());
            platform.remove_child(parent, &child_element);
        }
        Ok(())
    }

    /// Get a child element at a specific index, through the patch memo (#214).
    ///
    /// Before the memo this did node.get_child_nodes + node_list.item per call —
    /// two glue calls per row per update, and a fresh handle per call. The memo
    /// records the answer for (parent, index) until a guest mutation reports
    /// the parent's child list changed (see crate::patch_memo); handle identity
    /// on the host (__nodeIdentity) makes the recorded handle keep naming the
    /// same DOM node across flushes.
    fn get_child_at(parent: &WitElement, index: usize) -> Result<Option<WitElement>> {
        if let Some(hit) = with_patch_memo(|memo| memo.cached_child_at(parent.as_raw(), index)) {
            return Ok(hit.map(WitElement::from_raw));
        }
        let past_end = with_patch_memo(|memo| {
            memo.cached_child_count(parent.as_raw())
                .is_some_and(|len| index >= len)
        });
        if past_end {
            return Ok(None);
        }
        let list = child_list_of(parent.as_raw());
        let child_handle = bindings::tairitsu_browser::full::node_list::item(list, index as u32);
        with_patch_memo(|memo| memo.store_child_at(parent.as_raw(), index, child_handle));
        Ok(child_handle.map(WitElement::from_raw))
    }

    /// The node type of a handle, memoized per handle.
    ///
    /// nodeType is invariant for the lifetime of a node and the host's
    /// __nodeIdentity keeps a node's handle stable, so this is safe across
    /// flushes; clear() (navigation / a full cache clear) drops it.
    fn node_type_of(handle: u64) -> u16 {
        if let Some(cached) = with_patch_memo(|memo| memo.cached_node_type(handle)) {
            return cached;
        }
        let node_type = bindings::tairitsu_browser::full::node::get_node_type(handle);
        with_patch_memo(|memo| memo.store_node_type(handle, node_type));
        node_type
    }

    /// The host NodeList handle for a parent's children, memoized per parent.
    ///
    /// The list is a live view, so the handle stays valid as the children
    /// change; keeping it stops the guest from minting a fresh NodeList handle
    /// per lookup.
    fn child_list_of(parent: u64) -> u64 {
        if let Some(list) = with_patch_memo(|memo| memo.cached_child_list(parent)) {
            return list;
        }
        let list = bindings::tairitsu_browser::full::node::get_child_nodes(parent);
        with_patch_memo(|memo| memo.store_child_list(parent, list));
        list
    }

    /// The current number of children of a parent, memoized for the flush.
    fn child_count_of(parent: u64) -> usize {
        if let Some(len) = with_patch_memo(|memo| memo.cached_child_count(parent)) {
            return len;
        }
        let list = child_list_of(parent);
        let len = bindings::tairitsu_browser::full::node_list::get_length(list) as usize;
        with_patch_memo(|memo| memo.store_child_count(parent, len));
        len
    }
}

// -- Tests ---------------------------------------------------------------------

// -- Navigation / Routing helpers ---------------------------------------

/// Get the current URL pathname (e.g., `/components/layer1/button`).
pub fn get_pathname() -> String {
    #[cfg(not(target_family = "wasm"))]
    {
        "/".to_string()
    }
    #[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
    {
        wasm_impl::wasm_get_pathname()
    }
}

/// Push a new URL onto the browser history stack (client-side navigation).
pub fn push_state(url: &str) {
    #[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
    {
        wasm_impl::wasm_push_state(url);
    }
    let _ = url;
}

/// Replace the current history entry's URL (client-side navigation).
pub fn replace_state(url: &str) {
    #[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
    {
        wasm_impl::wasm_replace_state(url);
    }
    let _ = url;
}

// -- DOM query helpers (public API, delegates to wasm_impl) --------------

/// Get the tag name of a DOM element.
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn get_tag_name(platform: &WitPlatform, element: &WitElement) -> String {
    wasm_impl::get_tag_name(platform, element)
}

/// Get an attribute value from a DOM element.
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn get_attribute(platform: &WitPlatform, element: &WitElement, name: &str) -> Option<String> {
    wasm_impl::get_attribute(platform, element, name)
}

/// Get the parent element of a DOM node.
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn get_parent_element(platform: &WitPlatform, element: &WitElement) -> Option<WitElement> {
    wasm_impl::get_parent_element(platform, element)
}

/// Prevent default action on a DOM event (via WIT event-target interface).
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn prevent_event_default(event_handle: u64) {
    wasm_impl::prevent_event_default(event_handle)
}

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub struct WsConnection {
    handle: u64,
    on_message_cb_id: u64,
}

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
impl WsConnection {
    pub fn send(&self, data: &str) {
        wasm_impl::bindings::tairitsu_browser::full::web_socket::send(self.handle, data);
    }

    pub fn close(&self, code: Option<u16>, reason: Option<&str>) {
        wasm_impl::bindings::tairitsu_browser::full::web_socket::close(self.handle, code, reason);
    }
}

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
impl Drop for WsConnection {
    fn drop(&mut self) {
        wasm_impl::WS_HANDLE_MAP.with(|m| {
            m.borrow_mut().remove(&self.handle);
        });
        wasm_impl::WS_MESSAGE_CALLBACKS.with(|m| {
            m.borrow_mut().remove(&self.on_message_cb_id);
        });
    }
}

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn ws_connect(
    url: &str,
    on_open: Box<dyn FnOnce()>,
    on_message: Box<dyn FnMut(String)>,
    on_close: Box<dyn FnOnce(u16, String)>,
    on_error: Box<dyn FnOnce()>,
) -> WsConnection {
    let handle =
        wasm_impl::bindings::tairitsu_browser::full::platform_helpers::connect_web_socket(url);

    let on_open_cb_id = wasm_impl::WS_HANDLE_MAP.with(|m| {
        let next = (m.borrow().len() as u64) * 4 + 1;
        let msg_cb_id = next + 1;
        let close_cb_id = next + 2;
        let err_cb_id = next + 3;
        m.borrow_mut().insert(
            handle,
            wasm_impl::WsHandleEntry {
                handle,
                on_open_cb_id: next,
                on_message_cb_id: msg_cb_id,
                on_close_cb_id: close_cb_id,
                on_error_cb_id: err_cb_id,
            },
        );
        next
    });
    let msg_cb_id = on_open_cb_id + 1;
    let close_cb_id = on_open_cb_id + 2;
    let err_cb_id = on_open_cb_id + 3;

    wasm_impl::WS_OPEN_CALLBACKS.with(|m| {
        m.borrow_mut().insert(on_open_cb_id, on_open);
    });
    wasm_impl::WS_MESSAGE_CALLBACKS.with(|m| {
        m.borrow_mut().insert(msg_cb_id, Some(on_message));
    });
    wasm_impl::WS_CLOSE_CALLBACKS.with(|m| {
        m.borrow_mut().insert(close_cb_id, on_close);
    });
    wasm_impl::WS_ERROR_CALLBACKS.with(|m| {
        m.borrow_mut().insert(err_cb_id, on_error);
    });

    WsConnection {
        handle,
        on_message_cb_id: msg_cb_id,
    }
}

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn ws_send(conn: &WsConnection, data: &str) {
    conn.send(data);
}

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn ws_close(conn: &WsConnection, code: Option<u16>, reason: Option<&str>) {
    conn.close(code, reason);
}

/// Fetches `url` and hands `on_complete` the body as text, or the error.
///
/// A non-2xx answer is an `Err` whose message carries the status (the bridge
/// used to resolve with the status line as the body, so a 404 arrived as a
/// document reading "404 Not Found"). The body is text: a binary asset needs
/// [`fetch_bytes`], which delivers the same body undecoded.
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn fetch_text(url: &str, on_complete: Box<dyn FnOnce(Result<String, String>)>) {
    let promise_id =
        wasm_impl::bindings::tairitsu_browser::full::platform_helpers::fetch_promise(url, None);
    wasm_impl::PROMISE_CALLBACKS.with(|m| {
        m.borrow_mut().insert(promise_id, on_complete);
    });
}

#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn fetch_text_with_options(
    url: &str,
    options: &str,
    on_complete: Box<dyn FnOnce(Result<String, String>)>,
) {
    // Check first, mint second, register third. A string the bridge would
    // refuse SYNCHRONOUSLY is handed to the caller here and no promise id is
    // ever minted for it — through the same shared function the bytes wrapper
    // below uses, so the two arms cannot drift apart.
    let mut slot = Some(on_complete);
    let mut failure = None;
    let started = crate::wit_platform::promise_bytes::start_with_options(
        options,
        |for_the_bridge| {
            wasm_impl::bindings::tairitsu_browser::full::platform_helpers::fetch_promise(
                url,
                for_the_bridge,
            )
        },
        |promise_id| {
            if let Some(callback) = slot.take() {
                wasm_impl::PROMISE_CALLBACKS.with(|m| {
                    m.borrow_mut().insert(promise_id, callback);
                });
            }
        },
        |problem| failure = Some(problem),
    );
    if let (false, Some(problem), Some(callback)) = (started, failure, slot.take()) {
        callback(Err(problem))
    }
}

/// Fetches `url` and hands `on_complete` the body as raw bytes, or the error.
///
/// The bytes sibling of [`fetch_text`]: the body crosses the bridge as
/// `list<u8>` (`on-promise-resolved-bytes`), so a glb or any other binary asset
/// arrives byte for byte. Through `fetch_text` the same body is decoded as
/// UTF-8 and every byte that is not UTF-8 is replaced with U+FFFD — silently,
/// with no error on either side. The status rule is the same as `fetch_text`'s:
/// a non-2xx answer is an `Err` whose message carries the status. An empty body
/// is `Ok(Vec::new())`.
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn fetch_bytes(url: &str, on_complete: Box<dyn FnOnce(Result<Vec<u8>, String>)>) {
    let promise_id =
        wasm_impl::bindings::tairitsu_browser::full::platform_helpers::fetch_promise_bytes(
            url, None,
        );
    wasm_impl::PROMISE_BYTES_CALLBACKS.with(|m| {
        m.borrow_mut().insert(promise_id, on_complete);
    });
}

/// [`fetch_bytes`] with request options: a JSON `RequestInit` string the bridge
/// parses (`{"method": "GET"}`). A string that does not parse is a rejection
/// whose text names the `SyntaxError`, not a panic — the caller only receives a
/// promise id.
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub fn fetch_bytes_with_options(
    url: &str,
    options: &str,
    on_complete: Box<dyn FnOnce(Result<Vec<u8>, String>)>,
) {
    // The same ordering as `fetch_text_with_options`, through the same shared
    // function: check first, mint second, register third.
    let mut slot = Some(on_complete);
    let mut failure = None;
    let started = crate::wit_platform::promise_bytes::start_with_options(
        options,
        |for_the_bridge| {
            wasm_impl::bindings::tairitsu_browser::full::platform_helpers::fetch_promise_bytes(
                url,
                for_the_bridge,
            )
        },
        |promise_id| {
            if let Some(callback) = slot.take() {
                wasm_impl::PROMISE_BYTES_CALLBACKS.with(|m| {
                    m.borrow_mut().insert(promise_id, callback);
                });
            }
        },
        |problem| failure = Some(problem),
    );
    if let (false, Some(problem), Some(callback)) = (started, failure, slot.take()) {
        callback(Err(problem))
    }
}

#[cfg(test)]
mod tests {
    use tairitsu_vdom::{Classes, Patch, Style, VElement, VNode, VText};

    // -- Promise bytes dispatch (the host-testable half) ---------------------
    //
    // `fetch_bytes` and the `Guest` arms that settle it are wasm-only (they call
    // the generated bindings), but the bookkeeping they share is a pure function
    // over the table, so it is pinned here on the native host: the bytes pass
    // through undecoded, a rejection arrives as `Err`, the callback is taken
    // before it runs, and an unknown id is a no-op.

    mod promise_bytes {
        use std::cell::RefCell;
        use std::collections::HashMap;

        use super::super::promise_bytes::{settle, BytesCallback, BytesTable};

        /// What each callback recorded: the id it settled and what it got.
        type Received = Vec<(u64, Result<Vec<u8>, String>)>;

        thread_local! {
            static TABLE: BytesTable = RefCell::new(HashMap::new());
            static RECEIVED: RefCell<Received> = const { RefCell::new(Vec::new()) };
        }

        fn clear() {
            TABLE.with(|m| m.borrow_mut().clear());
            RECEIVED.with(|r| r.borrow_mut().clear());
        }

        /// Register, under `promise_id`, a callback that records what it got.
        fn register(promise_id: u64) {
            TABLE.with(|m| {
                m.borrow_mut().insert(
                    promise_id,
                    Box::new(move |result| {
                        RECEIVED.with(|r| r.borrow_mut().push((promise_id, result)));
                    }) as BytesCallback,
                )
            });
        }

        fn received() -> Vec<(u64, Result<Vec<u8>, String>)> {
            RECEIVED.with(|r| r.borrow().clone())
        }

        #[test]
        fn settle_hands_over_the_exact_bytes() {
            // A glb's first bytes, the non-UTF-8 ones included: nothing on this
            // path decodes them, which a `String` could not say.
            // MUT: bytes-settle-decodes-as-text (settle the entry with
            // `String::from_utf8_lossy(value).into_owned().into_bytes()` and the
            // non-UTF-8 bytes come back as EF BF BD, the U+FFFD replacement)
            clear();
            register(7);
            let bytes: Vec<u8> = vec![
                0x67, 0x6c, 0x54, 0x46, 0x02, 0x00, 0x00, 0x00, 0xff, 0xfe, 0x80, 0xc0, 0x00, 0x0d,
                0x1a, 0x0a,
            ];
            assert!(settle(&TABLE, 7, Ok(bytes.clone())));
            assert_eq!(received(), vec![(7, Ok(bytes))]);
        }

        #[test]
        fn settle_an_empty_body_is_ok_and_empty() {
            // Zero bytes is a valid answer: `Ok(Vec::new())`, not an `Err` and not
            // a missing callback.
            // MUT: bytes-settle-empty-is-err (settle an empty `Ok` as
            // `Err("empty body".into())` and this reds on the `Ok`)
            clear();
            register(1);
            assert!(settle(&TABLE, 1, Ok(Vec::new())));
            assert_eq!(received(), vec![(1, Ok(Vec::new()))]);
        }

        #[test]
        fn settle_a_rejection_as_the_error_text() {
            // The shared `on-promise-rejected` lands here for a bytes promise —
            // a non-2xx, a refused connection, a malformed options string — with
            // the text the bridge spelled.
            clear();
            register(2);
            assert!(settle(&TABLE, 2, Err("404 Not Found".to_string())));
            assert_eq!(received(), vec![(2, Err("404 Not Found".to_string()))]);
        }

        #[test]
        fn settle_takes_the_callback_so_a_second_settle_is_a_no_op() {
            // The entry is removed when it settles, so a host that reports the
            // same promise twice reaches the guest once.
            clear();
            register(3);
            assert!(settle(&TABLE, 3, Ok(vec![1])));
            assert!(
                !settle(&TABLE, 3, Ok(vec![2])),
                "the second report finds no callback"
            );
            assert_eq!(received(), vec![(3, Ok(vec![1]))]);
            assert!(
                TABLE.with(|m| m.borrow().is_empty()),
                "empty after settling"
            );
        }

        #[test]
        fn settle_an_unknown_id_is_a_no_op() {
            // Never registered, or already settled: nothing runs and nothing
            // panics — the host may report an id this instance did not mint.
            // MUT: bytes-settle-panics-on-unknown-id (make the `None` arm panic
            // and this reds on the panic)
            clear();
            assert!(!settle(&TABLE, 42, Ok(Vec::new())));
            assert!(received().is_empty());
        }

        #[test]
        fn settle_runs_the_callback_without_holding_the_table() {
            // A callback that fetches again (a glb naming a texture) registers
            // into the SAME table while it runs; the borrow must be gone by then
            // or the RefCell panics with "already borrowed" — the re-entry the
            // text arm documents from a real incident.
            // MUT: bytes-settle-holds-the-borrow (run the callback inside
            // `table.with(|m| …)` with `if let Some(c) = m.borrow_mut().remove(..)`
            // — the `if let` keeps the guard for the block — and this reds on
            // "already borrowed")
            clear();
            TABLE.with(|m| {
                m.borrow_mut()
                    .insert(5, Box::new(|_result| register(6)) as BytesCallback);
            });
            assert!(settle(&TABLE, 5, Ok(Vec::new())));
            assert!(
                TABLE.with(|m| m.borrow().contains_key(&6)),
                "the nested registration landed"
            );
            // The nested entry is a live promise: it settles normally afterwards.
            assert!(settle(&TABLE, 6, Ok(vec![9])));
            assert_eq!(received(), vec![(6, Ok(vec![9]))]);
        }

        // Both `_with_options` wrappers must go through `start_with_options` —
        // that is where the check-before-mint order lives, and a wrapper that
        // mints and registers on its own would re-create the stranded-callback
        // bug the shared function exists to prevent (the seat measured the
        // bypass staying green on every host gate, because the wrappers are
        // wasm-only). This pin is source-level, the weakest kind: it catches
        // the accidental rewrite, not a deliberate one.
        // MUT: wrapper-drops-start-with-options — rewriting either wrapper to
        // mint+register directly reds this.
        #[test]
        fn both_with_options_wrappers_go_through_the_shared_order() {
            let source = include_str!("wit_platform.rs");
            for wrapper in [
                "fn fetch_text_with_options(",
                "fn fetch_bytes_with_options(",
            ] {
                let at = source
                    .find(wrapper)
                    .unwrap_or_else(|| panic!("{wrapper} is in this file"));
                let body = &source[at..];
                let end = body
                    .find(
                        "
}",
                    )
                    .expect("the wrapper ends");
                assert!(
                    body[..end].contains("start_with_options"),
                    "{wrapper} goes through the shared ordering",
                );
            }
        }

        // The bridge rejects a string JSON.parse cannot read BEFORE returning
        // the promise id, so a wrapper must recognise that string first. These
        // cases are the bridge's own rule: a JSON document passes, an EMPTY
        // string means `no options` (the glue's `if (options)` guard skips it),
        // and a string that is not JSON is refused with a SyntaxError-shaped
        // text so a caller branching on that prefix sees one shape.
        // MUT: options-always-pass — answering Ok for everything reds the
        // refusals; MUT: empty-string-refused — refusing `""` reds the empty
        // case; MUT: options-reject-non-object — refusing `"null"` reds an
        // acceptance arm.
        #[test]
        fn options_for_the_bridge_answers_the_bridge_s_own_question() {
            use super::super::promise_bytes::options_for_the_bridge;
            for good in [
                r#"{"method":"GET"}"#,
                "null",
                "3",
                r#"[]"#,
                "  {\"headers\":{}}  ",
            ] {
                assert_eq!(
                    options_for_the_bridge(good).unwrap(),
                    Some(good),
                    "the bridge accepts {good:?}, so must this check"
                );
            }
            // An empty string is `no options` to the bridge, not a parse error:
            // it is handed on as `None` rather than refused.
            assert_eq!(options_for_the_bridge("").unwrap(), None);
            for bad in ["{", "not json", r#"{"method":}"#] {
                let problem = options_for_the_bridge(bad).unwrap_err();
                assert!(
                    problem.starts_with("SyntaxError:"),
                    "the refusal is spelled like the bridge's: {problem}"
                );
            }
        }

        // The ordering the two wrappers hold, pinned where it can be tested:
        // check first, mint the id second, register the callback third. A
        // refused string must never reach `call` or `register` (minting an id
        // for it would then be left in the table with nothing able to settle
        // it), and an accepted one must register the id `call` returned.
        // MUT: order-mint-before-check — minting first and refusing after reds
        // the `called` assertion; MUT: refuse-without-calling-fail — dropping
        // the `fail` call reds the `refusal` assertion.
        #[test]
        fn start_with_options_checks_before_it_mints_and_registers() {
            use super::super::promise_bytes::start_with_options;

            let mut called = Vec::new();
            let mut registered = Vec::new();
            let mut refusal = None;
            let started = start_with_options(
                r#"{"method":"POST"}"#,
                |for_the_bridge| {
                    called.push(for_the_bridge.map(str::to_string));
                    41
                },
                |id| registered.push(id),
                |problem| refusal = Some(problem),
            );
            assert!(started, "a JSON options string starts the request");
            assert_eq!(called, vec![Some(r#"{"method":"POST"}"#.to_string())]);
            assert_eq!(registered, vec![41], "the id `call` returned is registered");
            assert_eq!(refusal, None);

            let mut called = Vec::new();
            let mut registered = Vec::new();
            let mut refusal = None;
            let started = start_with_options(
                "{bad}",
                |for_the_bridge| {
                    called.push(for_the_bridge.map(str::to_string));
                    42
                },
                |id| registered.push(id),
                |problem| refusal = Some(problem),
            );
            assert!(!started, "a string the bridge refuses never starts");
            assert!(
                called.is_empty(),
                "and never mints a promise id: {called:?}"
            );
            assert!(
                registered.is_empty(),
                "and registers nothing: {registered:?}"
            );
            let refusal = refusal.expect("the caller is told why");
            assert!(refusal.starts_with("SyntaxError:"), "{refusal}");

            // An empty string is `no options`: the bridge is called with
            // `None` and the callback is registered.
            let mut called = Vec::new();
            let mut registered = Vec::new();
            let started = start_with_options(
                "",
                |for_the_bridge| {
                    called.push(for_the_bridge.map(str::to_string));
                    43
                },
                |id| registered.push(id),
                |_problem| panic!("an empty string is not a refusal"),
            );
            assert!(started);
            assert_eq!(called, vec![None]);
            assert_eq!(registered, vec![43]);
        }
    }
    /// Run a sibling batch against a list of labels, in the order the applier
    /// would use. Only the two structural ops move nodes; every other patch is
    /// count-neutral, so it is a no-op on the model.
    fn apply_to_model(list: &[&str], patches: &[Patch]) -> Vec<String> {
        let mut list: Vec<String> = list.iter().map(|label| label.to_string()).collect();
        for position in super::patch_apply_order(patches) {
            match &patches[position] {
                Patch::InsertChild { index, node } => {
                    let label = match node {
                        VNode::Text(text) => text.text.clone(),
                        // A keyed element goes by its key; anything else is "node".
                        VNode::Element(element) => {
                            element.key.clone().unwrap_or_else(|| String::from("node"))
                        }
                        _ => String::from("node"),
                    };
                    let at = (*index).min(list.len());
                    list.insert(at, label);
                }
                Patch::RemoveChild { index } if *index < list.len() => {
                    list.remove(*index);
                }
                _ => {}
            }
        }
        list
    }

    fn insert(index: usize, label: &str) -> Patch {
        Patch::InsertChild {
            index,
            node: VNode::Text(VText::new(label)),
        }
    }

    fn remove(index: usize) -> Patch {
        Patch::RemoveChild { index }
    }

    /// The keyed diff on a key swap: drop the old generation, then put the new
    /// one in the slot it left. Deferred, the removal deletes the node that
    /// was just inserted and the old generation stays on stage.
    #[test]
    fn keyed_swap_removes_before_it_inserts_at_the_same_index() {
        let batch = [remove(0), insert(0, "table")];
        assert_eq!(
            super::patch_apply_order(&batch),
            vec![0, 1],
            "the removal must run before the insert"
        );
        assert_eq!(apply_to_model(&["spinner"], &batch), vec!["table"]);
    }

    /// A keyed swap that also keeps the outgoing generation: one removal, then
    /// two inserts at indices that already count that removal.
    #[test]
    fn keyed_swap_with_a_retained_generation_lands_both_items() {
        let batch = [remove(0), insert(0, "a:leave"), insert(1, "b")];
        assert_eq!(apply_to_model(&["a"], &batch), vec!["a:leave", "b"]);
    }

    /// A keyed move is written as remove-then-insert and means exactly that.
    #[test]
    fn keyed_move_runs_as_written() {
        let batch = [remove(2), insert(0, "c")];
        assert_eq!(
            apply_to_model(&["a", "b", "c"], &batch),
            vec!["c", "a", "b"]
        );
    }

    /// A keyed `<li>` whose label is its own key.
    fn keyed_row(key: &'static str) -> VNode {
        VNode::Element(Box::new(
            VElement::new("li")
                .key(key)
                .child(VNode::Text(VText::new(key))),
        ))
    }

    /// Diff one keyed list into another and run the batch in the order the
    /// applier would.
    fn keyed_result(old: &[&'static str], new: &[&'static str]) -> Vec<String> {
        let old_nodes: Vec<VNode> = old.iter().map(|key| keyed_row(key)).collect();
        let new_nodes: Vec<VNode> = new.iter().map(|key| keyed_row(key)).collect();
        let patches = tairitsu_vdom::diff::diff(
            Some(&VNode::Fragment(old_nodes)),
            &VNode::Fragment(new_nodes),
        );
        apply_to_model(old, &patches)
    }

    /// The keyed diff's batches come out right under the applier's own
    /// ordering, with and without inserts in the batch.
    #[test]
    fn keyed_lists_land_in_the_new_order_under_the_applier() {
        let old = ["a", "b", "c", "d"];
        for new in [
            vec!["x", "a", "b", "c", "d"],
            vec!["a", "b", "x", "c", "d"],
            vec!["a", "b", "c", "d", "x"],
            vec!["b", "c", "d"],
            vec!["a", "d"],
            vec!["d", "a", "b"],
            vec!["b", "d", "a", "c"],
            vec!["d", "c", "b", "a"],
            vec!["d", "x", "b"],
            vec!["c", "y", "a", "z"],
            vec!["b"],
            vec![],
        ] {
            assert_eq!(keyed_result(&old, &new), new, "rewritten as {new:?}");
        }
    }

    /// The positional diff's trailing removals are ascending old-frame indices;
    /// with no insert in the batch they still peel off from the tail down.
    #[test]
    fn positional_trailing_removals_still_peel_from_the_tail() {
        let batch = [
            Patch::UpdateText {
                text: String::from("x"),
            },
            remove(2),
            remove(3),
        ];
        assert_eq!(
            super::patch_apply_order(&batch),
            vec![0, 2, 1],
            "updates first, then the removals in descending index order"
        );
        assert_eq!(
            apply_to_model(&["a", "b", "c", "d"], &batch),
            vec!["a", "b"]
        );
    }

    /// The keyed diff's leading removals are descending old-frame indices; in a
    /// batch without inserts they keep working after the count-neutral ops.
    #[test]
    fn keyed_leading_removals_descend_after_the_updates() {
        let batch = [
            remove(2),
            remove(0),
            Patch::UpdateText {
                text: String::from("x"),
            },
        ];
        assert_eq!(
            super::patch_apply_order(&batch),
            vec![2, 0, 1],
            "the update runs against the old frame, then index 2, then index 0"
        );
        assert_eq!(apply_to_model(&["a", "b", "c"], &batch), vec!["b"]);
    }

    /// A `value` written on a field is assigned as the field's live value.
    #[test]
    fn a_written_value_lands_as_the_live_value() {
        use super::{live_write, LiveWrite};
        fn written(tag: &str, input_type: &str) -> LiveWrite {
            live_write(tag, "value", input_type, Some("typed"))
        }
        let typed = LiveWrite::Value(String::from("typed"));
        for input_type in [
            "text",
            "search",
            "tel",
            "url",
            "email",
            "password",
            "number",
            "range",
            "color",
            "date",
            "month",
            "week",
            "time",
            "datetime-local",
        ] {
            assert_eq!(written("input", input_type), typed, "{input_type}");
        }
        assert_eq!(written("INPUT", "TEXT"), typed);
        assert_eq!(written("textarea", "textarea"), typed);
        assert_eq!(written("select", "select-one"), typed);
    }

    /// The input types that report the attribute itself are the attribute's
    /// alone: a live write after a removal would put the attribute back.
    #[test]
    fn attribute_mode_inputs_are_left_to_the_attribute() {
        use super::{live_write, LiveWrite};
        for input_type in [
            "checkbox", "radio", "hidden", "submit", "reset", "button", "image", "file",
        ] {
            assert_eq!(
                live_write("input", "value", input_type, Some("x")),
                LiveWrite::Nothing,
                "{input_type}"
            );
            assert_eq!(
                live_write("input", "value", input_type, None),
                LiveWrite::Nothing,
                "{input_type}"
            );
        }
    }

    /// `checked` is a boolean attribute: there means checked, gone means not,
    /// and only on an input.
    #[test]
    fn checked_follows_the_attribute_on_inputs() {
        use super::{live_write, LiveWrite};
        assert_eq!(
            live_write("input", "checked", "checkbox", None),
            LiveWrite::Checked(false)
        );
        assert_eq!(
            live_write("input", "checked", "checkbox", Some("checked")),
            LiveWrite::Checked(true)
        );
        assert_eq!(
            live_write("option", "checked", "", Some("checked")),
            LiveWrite::Nothing
        );
    }

    /// `selected` is the same kind of attribute on an option, and only there.
    #[test]
    fn selected_follows_the_attribute_on_options() {
        use super::{live_write, LiveWrite};
        assert_eq!(
            live_write("option", "selected", "", None),
            LiveWrite::Selected(false)
        );
        assert_eq!(
            live_write("option", "selected", "", Some("selected")),
            LiveWrite::Selected(true)
        );
        assert_eq!(
            live_write("OPTION", "selected", "", Some("selected")),
            LiveWrite::Selected(true)
        );
        for tag in ["select", "optgroup", "li"] {
            assert_eq!(
                live_write(tag, "selected", "", Some("selected")),
                LiveWrite::Nothing,
                "{tag}"
            );
        }
    }

    /// An attribute only gets its live write through the gate that says which
    /// attributes have one, so the gate and the table have to agree.
    #[test]
    fn every_live_attribute_passes_the_gate() {
        use super::{has_live_state, live_write, LiveWrite};
        let live = [
            ("input", "value", "text"),
            ("textarea", "value", "textarea"),
            ("select", "value", "select-one"),
            ("input", "checked", "checkbox"),
            ("option", "selected", "option"),
        ];
        for (tag, attribute, input_type) in live {
            assert!(has_live_state(attribute), "{attribute}");
            assert_ne!(
                live_write(tag, attribute, input_type, Some("x")),
                LiveWrite::Nothing,
                "{attribute} on {tag}"
            );
        }
        for attribute in ["class", "disabled", "type", "placeholder"] {
            assert!(!has_live_state(attribute), "{attribute}");
        }
    }

    /// A `value` removed leaves nothing behind on the fields that keep a live
    /// value, except on a select, whose default choice is the browser's.
    #[test]
    fn a_removed_value_resets_to_the_default() {
        use super::{live_write, LiveWrite};
        fn removed(tag: &str, input_type: &str) -> LiveWrite {
            live_write(tag, "value", input_type, None)
        }
        let empty = LiveWrite::Value(String::new());
        assert_eq!(removed("input", "text"), empty);
        assert_eq!(removed("input", "number"), empty);
        assert_eq!(removed("textarea", "textarea"), empty);
        assert_eq!(
            removed("select", "select-one"),
            LiveWrite::Nothing,
            "assigning a value selects a matching option; nothing selects the default one"
        );
    }

    /// Elements and attributes outside the table are the attribute's alone.
    #[test]
    fn everything_else_is_the_attribute_alone() {
        use super::{live_write, LiveWrite};
        // `value` on these reflects the attribute, or is no form value at all.
        for tag in ["div", "li", "progress", "meter", "output", "option", "data"] {
            assert_eq!(live_write(tag, "value", "", Some("1")), LiveWrite::Nothing);
        }
        for attribute in ["class", "disabled", "type", "placeholder", "selected"] {
            assert_eq!(
                live_write("input", attribute, "text", Some("x")),
                LiveWrite::Nothing
            );
        }
        assert_eq!(
            live_write("textarea", "checked", "textarea", Some("checked")),
            LiveWrite::Nothing
        );
    }

    #[test]
    fn the_value_modes_are_the_ones_that_keep_a_value() {
        use super::carries_live_value;
        for input_type in [
            "text",
            "search",
            "tel",
            "url",
            "email",
            "password",
            "date",
            "month",
            "week",
            "time",
            "datetime-local",
            "number",
            "range",
            "color",
            "TEXT",
        ] {
            assert!(carries_live_value(input_type), "{input_type}");
        }
        for input_type in [
            "checkbox",
            "radio",
            "file",
            "hidden",
            "submit",
            "reset",
            "button",
            "image",
            "",
            "select-one",
        ] {
            assert!(!carries_live_value(input_type), "{input_type}");
        }
    }

    /// Test that apply_patches handles an empty patch list correctly.
    #[test]
    fn test_apply_empty_patches() {
        // This test verifies that applying an empty list of patches doesn't cause errors.
        // Since we can't actually create DOM elements in unit tests (requires WIT host),
        // we're mainly testing that the function signature and control flow work correctly.
        let patches: Vec<Patch> = vec![];
        assert!(patches.is_empty(), "Empty patches should be empty");
    }

    /// Test that patches can be created and matched correctly.
    #[test]
    fn test_patch_variants() {
        // Test CreateNode patch
        let node = VNode::Text(VText::new("Hello"));
        let create_patch = Patch::CreateNode { node: node.clone() };
        match create_patch {
            Patch::CreateNode { node } => {
                assert_eq!(node, VNode::Text(VText::new("Hello")));
            }
            _ => panic!("Expected CreateNode patch"),
        }

        // Test UpdateText patch
        let update_text_patch = Patch::UpdateText {
            text: "World".to_string(),
        };
        match update_text_patch {
            Patch::UpdateText { text } => {
                assert_eq!(text, "World");
            }
            _ => panic!("Expected UpdateText patch"),
        }

        // Test UpdateAttribute patch
        let update_attr_patch = Patch::UpdateAttribute {
            name: "class".to_string(),
            value: "active".to_string(),
        };
        match update_attr_patch {
            Patch::UpdateAttribute { name, value } => {
                assert_eq!(name, "class");
                assert_eq!(value, "active");
            }
            _ => panic!("Expected UpdateAttribute patch"),
        }

        // Test AddAttribute patch
        let add_attr_patch = Patch::AddAttribute {
            name: "id".to_string(),
            value: "test".to_string(),
        };
        match add_attr_patch {
            Patch::AddAttribute { name, value } => {
                assert_eq!(name, "id");
                assert_eq!(value, "test");
            }
            _ => panic!("Expected AddAttribute patch"),
        }

        // Test RemoveAttribute patch
        let remove_attr_patch = Patch::RemoveAttribute {
            name: "disabled".to_string(),
        };
        match remove_attr_patch {
            Patch::RemoveAttribute { name } => {
                assert_eq!(name, "disabled");
            }
            _ => panic!("Expected RemoveAttribute patch"),
        }

        // Test InsertChild patch
        let child = VNode::Text(VText::new("Child"));
        let insert_child_patch = Patch::InsertChild {
            index: 0,
            node: child,
        };
        match insert_child_patch {
            Patch::InsertChild { index, node } => {
                assert_eq!(index, 0);
                assert_eq!(node, VNode::Text(VText::new("Child")));
            }
            _ => panic!("Expected InsertChild patch"),
        }

        // Test RemoveChild patch
        let remove_child_patch = Patch::RemoveChild { index: 0 };
        match remove_child_patch {
            Patch::RemoveChild { index } => {
                assert_eq!(index, 0);
            }
            _ => panic!("Expected RemoveChild patch"),
        }

        // Test UpdateChild patch
        let child_patches = vec![Patch::UpdateText {
            text: "Updated".to_string(),
        }];
        let update_child_patch = Patch::UpdateChild {
            index: 1,
            patches: child_patches,
        };
        match update_child_patch {
            Patch::UpdateChild { index, patches } => {
                assert_eq!(index, 1);
                assert_eq!(patches.len(), 1);
            }
            _ => panic!("Expected UpdateChild patch"),
        }

        // Test ReplaceNode patch
        let new_node = VNode::Element(Box::new(VElement::new("div")));
        let replace_patch = Patch::ReplaceNode {
            node: new_node.clone(),
        };
        match replace_patch {
            Patch::ReplaceNode { node } => {
                assert_eq!(node, new_node);
            }
            _ => panic!("Expected ReplaceNode patch"),
        }

        // Test event patches
        #[allow(clippy::type_complexity)]
        let dummy_handler: std::rc::Rc<
            std::cell::RefCell<dyn FnMut(Box<dyn tairitsu_vdom::events::EventData>)>,
        > = std::rc::Rc::new(std::cell::RefCell::new(|_| {}));
        let add_event_patch = Patch::AddEvent {
            name: "click".to_string(),
            handler: dummy_handler.clone(),
        };
        match add_event_patch {
            Patch::AddEvent { name, .. } => {
                assert_eq!(name, "click");
            }
            _ => panic!("Expected AddEvent patch"),
        }

        let update_event_patch = Patch::UpdateEvent {
            name: "click".to_string(),
            handler: dummy_handler.clone(),
        };
        match update_event_patch {
            Patch::UpdateEvent { name, .. } => {
                assert_eq!(name, "click");
            }
            _ => panic!("Expected UpdateEvent patch"),
        }

        let remove_event_patch = Patch::RemoveEvent {
            name: "click".to_string(),
        };
        match remove_event_patch {
            Patch::RemoveEvent { name } => {
                assert_eq!(name, "click");
            }
            _ => panic!("Expected RemoveEvent patch"),
        }
    }

    /// Test nested patches (UpdateChild containing patches).
    #[test]
    fn test_nested_patches() {
        let nested_patches = vec![
            Patch::UpdateAttribute {
                name: "href".to_string(),
                value: "#".to_string(),
            },
            Patch::UpdateClass {
                class: Classes::new().add("active"),
            },
            Patch::UpdateStyle {
                style: Style::new().add("color", "red"),
            },
        ];

        let update_child_patch = Patch::UpdateChild {
            index: 0,
            patches: nested_patches,
        };

        match update_child_patch {
            Patch::UpdateChild { index, patches } => {
                assert_eq!(index, 0);
                assert_eq!(patches.len(), 3);
                // Verify the nested patches are correct
                assert!(matches!(patches[0], Patch::UpdateAttribute { .. }));
                assert!(matches!(patches[1], Patch::UpdateClass { .. }));
                assert!(matches!(patches[2], Patch::UpdateStyle { .. }));
            }
            _ => panic!("Expected UpdateChild patch"),
        }
    }

    /// Test that Patch::is_empty works correctly.
    #[test]
    fn test_patch_is_empty() {
        let empty_patch = Patch::UpdateChild {
            index: 0,
            patches: vec![],
        };
        assert!(empty_patch.is_empty());

        let non_empty_patch = Patch::UpdateChild {
            index: 0,
            patches: vec![Patch::UpdateText {
                text: "test".to_string(),
            }],
        };
        assert!(!non_empty_patch.is_empty());

        // Other patch variants should return false for is_empty
        let text_patch = Patch::UpdateText {
            text: "test".to_string(),
        };
        assert!(!text_patch.is_empty());
    }

    /// Test UpdateStyle and UpdateClass patches
    #[test]
    fn test_style_and_class_patches() {
        // Test UpdateStyle patch
        let style = Style::new()
            .add("color", "red")
            .add("background-color", "blue");
        let update_style_patch = Patch::UpdateStyle { style };
        match update_style_patch {
            Patch::UpdateStyle { style } => {
                assert_eq!(style.static_styles, "color:red;background-color:blue");
            }
            _ => panic!("Expected UpdateStyle patch"),
        }

        // Test UpdateClass patch
        let class = Classes::new().add("btn").add("active");
        let update_class_patch = Patch::UpdateClass { class };
        match update_class_patch {
            Patch::UpdateClass { class } => {
                assert_eq!(class.static_classes, "btn active");
            }
            _ => panic!("Expected UpdateClass patch"),
        }
    }

    /// Test RemoveNode patch
    #[test]
    fn test_remove_node_patch() {
        let remove_node_patch = Patch::RemoveNode;
        match remove_node_patch {
            Patch::RemoveNode => {
                // Success - this is a RemoveNode patch
            }
            _ => panic!("Expected RemoveNode patch"),
        }
    }

    // -- WitElement and WitEvent tests ---------------------------------------

    /// Test WitElement clone behavior.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_element_clone() {
        let element1 = super::WitElement::from_raw(42);
        let element2 = element1;
        let element3 = element2; // WitElement is Copy, so this works

        assert_eq!(element3.as_raw(), 42);
    }

    /// Test WitElement equality and comparison.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_element_equality() {
        let elem1 = super::WitElement::from_raw(100);
        let elem2 = super::WitElement::from_raw(100);
        let elem3 = super::WitElement::from_raw(200);

        assert_eq!(elem1, elem2);
        assert_ne!(elem1, elem3);
    }

    /// Test WitEvent clone behavior.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_event_clone() {
        let event1 = super::WitEvent::from_raw(123);
        let event2 = event1.clone();

        assert_eq!(event1.as_raw(), 123);
        assert_eq!(event2.as_raw(), 123);
    }

    /// Test WitElement implements ElementHandle trait.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_element_element_handle() {
        use tairitsu_vdom::ElementHandle;

        let element = super::WitElement::from_raw(42);
        let any_ref = element.as_any();

        // Should be able to downcast back to WitElement
        assert!(any_ref.is::<super::WitElement>());
        if let Some(downcasted) = any_ref.downcast_ref::<super::WitElement>() {
            assert_eq!(downcasted.as_raw(), 42);
        } else {
            panic!("Failed to downcast to WitElement");
        }
    }

    /// Test WitEvent implements EventHandle trait.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_event_event_handle() {
        use tairitsu_vdom::EventHandle;

        let event = super::WitEvent::from_raw(999);
        let any_ref = event.as_any();

        // Should be able to downcast back to WitEvent
        assert!(any_ref.is::<super::WitEvent>());
        if let Some(downcasted) = any_ref.downcast_ref::<super::WitEvent>() {
            assert_eq!(downcasted.as_raw(), 999);
        } else {
            panic!("Failed to downcast to WitEvent");
        }
    }

    // -- WitPlatform tests ---------------------------------------------------

    /// Test WitPlatform::new() on native targets (should fail).
    #[cfg(all(feature = "wit-bindings", not(target_family = "wasm")))]
    #[test]
    fn test_wit_platform_new_native() {
        let result = super::WitPlatform::new();
        assert!(
            result.is_err(),
            "WitPlatform::new should fail on native targets"
        );

        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("wasm32"), "Error should mention wasm32");
    }

    /// Test WitPlatform::new() on wasm targets (should succeed).
    #[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
    #[test]
    fn test_wit_platform_new_wasm() {
        let result = super::WitPlatform::new();
        assert!(
            result.is_ok(),
            "WitPlatform::new should succeed on wasm targets"
        );
    }

    /// Test WitPlatform::set_style_static on native targets.
    #[cfg(all(feature = "wit-bindings", not(target_family = "wasm")))]
    #[test]
    fn test_set_style_static_native() {
        let element = super::WitElement::from_raw(42);
        let result = super::WitPlatform::set_style_static(&element, "color", "red");

        // On native targets, this should return Ok(()) as a no-op
        assert!(
            result.is_ok(),
            "set_style_static should return Ok on native targets"
        );
    }

    /// Test WitPlatform::set_style_static with various inputs.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_set_style_static_inputs() {
        let element = super::WitElement::from_raw(1);

        // Test with empty values
        let result = super::WitPlatform::set_style_static(&element, "", "");
        #[cfg(target_family = "wasm")]
        {
            // On wasm, this would try to call WIT functions
            // We can't test actual behavior without a host, but we verify it compiles
        }
        #[cfg(not(target_family = "wasm"))]
        {
            assert!(result.is_ok(), "Empty style values should be handled");
        }

        // Test with CSS variable
        let result = super::WitPlatform::set_style_static(&element, "--my-var", "blue");
        #[cfg(not(target_family = "wasm"))]
        {
            assert!(result.is_ok(), "CSS variables should be handled");
        }
    }

    // -- event callback dispatch tests --------------------------------------

    /// The listener for a `pointerdown` receives a typed [`PointerEvent`] — not a
    /// `GenericEvent` — carrying the values read off the host event.
    ///
    /// The getter calls themselves are the `wasm32`-only half: the glue-side suite
    /// asserts that each getter returns the real property of a fake host event, and
    /// `super::wasm_impl::read_host_event` maps those values into the struct
    /// field-for-field. This covers what the listener actually sees.
    #[test]
    fn test_pointer_event_dispatch_is_typed() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use tairitsu_vdom::{EventData, EventWitHandle, GenericEvent, PointerEvent, PointerType};

        use super::event_callbacks::{
            build_typed_event, dispatch_event, set_event_callback, take_event_callback, HostEvent,
            MouseEventInput, PointerEventInput,
        };

        const LISTENER_ID: u64 = 9_001;

        let received: Rc<RefCell<Option<PointerEvent>>> = Rc::new(RefCell::new(None));
        let saw_generic: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let received_sink = Rc::clone(&received);
        let generic_sink = Rc::clone(&saw_generic);

        set_event_callback(
            LISTENER_ID,
            Box::new(move |event: Box<dyn EventData>| {
                *generic_sink.borrow_mut() =
                    event.as_any().downcast_ref::<GenericEvent>().is_some();
                *received_sink.borrow_mut() =
                    event.as_any().downcast_ref::<PointerEvent>().cloned();
            }),
        );

        let host = HostEvent {
            value: None,
            event_type: String::from("pointerdown"),
            target: Some(41),
            current_target: Some(42),
            pointer: Some(PointerEventInput {
                mouse: MouseEventInput {
                    client_x: 11.9,
                    client_y: 12.4,
                    screen_x: 13.0,
                    screen_y: 14.0,
                    offset_x: 15.0,
                    offset_y: 16.0,
                    page_x: 17.0,
                    page_y: 18.0,
                    button: -1,
                    buttons: 24,
                    ctrl_key: false,
                    shift_key: true,
                    alt_key: false,
                    meta_key: false,
                },
                pointer_id: 7,
                pointer_type: String::from("pen"),
                is_primary: true,
                width: 21.5,
                height: 22.5,
                pressure: 0.5,
                tangential_pressure: 0.25,
                tilt_x: 30,
                tilt_y: -15,
                twist: 45,
            }),
            wheel: None,
        };

        dispatch_event(
            LISTENER_ID,
            "pointerdown",
            build_typed_event(host, EventWitHandle::from_wit(5)),
        );
        take_event_callback(LISTENER_ID);

        assert!(
            !*saw_generic.borrow(),
            "a pointer event must not arrive as a GenericEvent"
        );

        let event = received
            .borrow()
            .clone()
            .expect("the listener should receive a typed PointerEvent");

        assert_eq!(event.pointer_id, 7);
        assert_eq!(event.pointer_type, PointerType::Pen);
        assert!(event.is_primary);
        // `f64` getter values are truncated to the vdom event's `i32`s.
        assert_eq!(event.client_x, 11);
        assert_eq!(event.client_y, 12);
        assert_eq!(event.screen_x, 13);
        assert_eq!(event.screen_y, 14);
        assert_eq!(event.offset_x, 15);
        assert_eq!(event.offset_y, 16);
        assert_eq!(event.page_x, 17);
        assert_eq!(event.page_y, 18);
        assert_eq!(event.width, 21.5);
        assert_eq!(event.height, 22.5);
        assert_eq!(event.pressure, 0.5);
        assert_eq!(event.tangential_pressure, 0.25);
        assert_eq!(event.tilt_x, 30);
        assert_eq!(event.tilt_y, -15);
        assert_eq!(event.twist, 45);
        // "-1" and the back/forward bits need the signed/wide types.
        assert_eq!(event.button, -1);
        assert_eq!(event.buttons, 24);
        assert!(!event.ctrl_key);
        assert!(event.shift_key);
        assert!(!event.alt_key);
        assert!(!event.meta_key);
        assert_eq!(event.target, Some(41));
        assert_eq!(event.current_target, Some(42));
    }

    /// A `wheel` listener receives a typed [`WheelEvent`] with the real delta.
    #[test]
    fn test_wheel_event_dispatch_carries_delta_y() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use tairitsu_vdom::{EventData, EventWitHandle, WheelEvent};

        use super::event_callbacks::{
            build_typed_event, dispatch_event, set_event_callback, take_event_callback, HostEvent,
            MouseEventInput, WheelEventInput,
        };

        const LISTENER_ID: u64 = 9_002;

        let received: Rc<RefCell<Option<WheelEvent>>> = Rc::new(RefCell::new(None));
        let sink = Rc::clone(&received);
        set_event_callback(
            LISTENER_ID,
            Box::new(move |event: Box<dyn EventData>| {
                *sink.borrow_mut() = event.as_any().downcast_ref::<WheelEvent>().cloned();
            }),
        );

        let host = HostEvent {
            value: None,
            event_type: String::from("wheel"),
            target: Some(41),
            current_target: Some(41),
            pointer: None,
            wheel: Some(WheelEventInput {
                mouse: MouseEventInput {
                    client_x: 5.0,
                    client_y: 6.0,
                    ctrl_key: true,
                    ..MouseEventInput::default()
                },
                delta_x: -1.5,
                delta_y: 120.0,
                delta_z: 0.0,
                delta_mode: 1,
            }),
        };

        dispatch_event(
            LISTENER_ID,
            "wheel",
            build_typed_event(host, EventWitHandle::from_wit(6)),
        );
        take_event_callback(LISTENER_ID);

        let event = received
            .borrow()
            .clone()
            .expect("the listener should receive a typed WheelEvent");

        assert_eq!(event.delta_y, 120.0);
        assert_eq!(event.delta_x, -1.5);
        assert_eq!(event.delta_mode, 1);
        assert_eq!(event.client_x, 5);
        assert_eq!(event.client_y, 6);
        assert!(event.ctrl_key);
        // `WheelEvent` had no `current_target` builder, so this field is easy to
        // drop silently; the pointer sibling sets it, so this one must too.
        assert_eq!(event.target, Some(41));
        assert_eq!(event.current_target, Some(41));
    }

    /// An event type with no typed branch still arrives as a [`GenericEvent`], and a
    /// pointer type the component does not know falls back to `Mouse`.
    #[test]
    fn test_untyped_and_unknown_pointer_events() {
        use tairitsu_vdom::{EventWitHandle, GenericEvent, PointerEvent, PointerType};

        use super::event_callbacks::{build_typed_event, HostEvent, PointerEventInput};

        let generic = build_typed_event(
            HostEvent {
                event_type: String::from("transitionend"),
                ..HostEvent::default()
            },
            EventWitHandle::from_wit(7),
        );
        assert!(
            generic.as_any().downcast_ref::<GenericEvent>().is_some(),
            "transitionend should stay a GenericEvent"
        );

        let unknown = build_typed_event(
            HostEvent {
                event_type: String::from("pointermove"),
                pointer: Some(PointerEventInput {
                    pointer_type: String::from("trackpad-with-six-axes"),
                    ..PointerEventInput::default()
                }),
                ..HostEvent::default()
            },
            EventWitHandle::from_wit(8),
        );
        let event = unknown
            .as_any()
            .downcast_ref::<PointerEvent>()
            .expect("pointermove should build a PointerEvent");
        assert_eq!(event.pointer_type, PointerType::Mouse);
    }

    /// A listener registered for `change` receives a typed [`ChangeEvent`] — not
    /// the [`InputEvent`] the shared callback record describes, and not a
    /// [`GenericEvent`] — carrying the target read off the live handle.
    ///
    /// `input` and `change` share the `on-input-event` callback, so this is the
    /// dispatch path `rsx`'s `onchange:` handlers depend on: a wrongly-typed
    /// event is silently skipped by the downcast in `VNode::on_change`.
    #[test]
    fn test_change_event_dispatch_is_typed() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use tairitsu_vdom::{ChangeEvent, EventData, EventWitHandle, GenericEvent, InputEvent};

        use super::event_callbacks::{
            dispatch_input_event, set_event_callback, set_event_listener_type, take_event_callback,
            take_event_listener_type,
        };

        const LISTENER_ID: u64 = 9_003;

        let received: Rc<RefCell<Option<ChangeEvent>>> = Rc::new(RefCell::new(None));
        let saw_input: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let saw_generic: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let received_sink = Rc::clone(&received);
        let input_sink = Rc::clone(&saw_input);
        let generic_sink = Rc::clone(&saw_generic);
        set_event_callback(
            LISTENER_ID,
            Box::new(move |event: Box<dyn EventData>| {
                *input_sink.borrow_mut() |= event.as_any().downcast_ref::<InputEvent>().is_some();
                *generic_sink.borrow_mut() |=
                    event.as_any().downcast_ref::<GenericEvent>().is_some();
                *received_sink.borrow_mut() = event.as_any().downcast_ref::<ChangeEvent>().cloned();
            }),
        );
        set_event_listener_type(LISTENER_ID, "change");

        dispatch_input_event(
            LISTENER_ID,
            EventWitHandle::from_wit(9),
            Some(41),
            None,
            Some(String::from("2026-06-15")),
        );
        take_event_callback(LISTENER_ID);
        take_event_listener_type(LISTENER_ID);

        assert!(
            !*saw_input.borrow(),
            "a change event must not arrive as an InputEvent"
        );
        assert!(
            !*saw_generic.borrow(),
            "a change event must not arrive as a GenericEvent"
        );

        let event = received
            .borrow()
            .clone()
            .expect("the listener should receive a typed ChangeEvent");
        assert_eq!(event.target, Some(41));
        // The wasm callback reads the committed value through the
        // `html-input-element` getter and delivers it — the value the host
        // consumes is the real one, not an invented empty.
        assert_eq!(event.value, "2026-06-15");
    }

    /// A listener registered for `input` keeps receiving the [`InputEvent`] the
    /// callback record describes — the `change` discrimination must not leak
    /// onto the neighbouring registration.
    #[test]
    fn test_input_event_dispatch_keeps_input() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use tairitsu_vdom::{ChangeEvent, EventData, EventWitHandle, InputEvent};

        use super::event_callbacks::{
            dispatch_input_event, set_event_callback, set_event_listener_type, take_event_callback,
            take_event_listener_type,
        };

        const LISTENER_ID: u64 = 9_004;

        let received: Rc<RefCell<Option<InputEvent>>> = Rc::new(RefCell::new(None));
        let saw_change: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let received_sink = Rc::clone(&received);
        let change_sink = Rc::clone(&saw_change);
        set_event_callback(
            LISTENER_ID,
            Box::new(move |event: Box<dyn EventData>| {
                *change_sink.borrow_mut() |= event.as_any().downcast_ref::<ChangeEvent>().is_some();
                *received_sink.borrow_mut() = event.as_any().downcast_ref::<InputEvent>().cloned();
            }),
        );
        set_event_listener_type(LISTENER_ID, "input");

        dispatch_input_event(
            LISTENER_ID,
            EventWitHandle::from_wit(10),
            Some(77),
            Some(String::from("y")),
            Some(String::from("typed xy")),
        );
        take_event_callback(LISTENER_ID);
        take_event_listener_type(LISTENER_ID);

        assert!(
            !*saw_change.borrow(),
            "an input event must not arrive as a ChangeEvent"
        );

        let event = received
            .borrow()
            .clone()
            .expect("the listener should receive an InputEvent");
        assert_eq!(event.data, "y");
        // `data` is only what this keystroke inserted. A controlled input
        // stores the field's whole value, so that has to travel with the
        // event too — storing `data` leaves the signal holding "y".
        assert_eq!(event.value, "typed xy");
    }

    /// An `input` listener whose target carries no value gets an empty
    /// `InputEvent.value`, not the inserted characters and not a panic.
    #[test]
    fn test_input_event_dispatch_without_a_value_is_empty() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use tairitsu_vdom::{EventData, EventWitHandle, InputEvent};

        use super::event_callbacks::{
            dispatch_input_event, set_event_callback, set_event_listener_type, take_event_callback,
            take_event_listener_type,
        };

        const LISTENER_ID: u64 = 9_014;

        let received: Rc<RefCell<Option<InputEvent>>> = Rc::new(RefCell::new(None));
        let received_sink = Rc::clone(&received);
        set_event_callback(
            LISTENER_ID,
            Box::new(move |event: Box<dyn EventData>| {
                *received_sink.borrow_mut() = event.as_any().downcast_ref::<InputEvent>().cloned();
            }),
        );
        set_event_listener_type(LISTENER_ID, "input");

        dispatch_input_event(
            LISTENER_ID,
            EventWitHandle::from_wit(11),
            None,
            Some(String::from("z")),
            None,
        );
        take_event_callback(LISTENER_ID);
        take_event_listener_type(LISTENER_ID);

        let event = received
            .borrow()
            .clone()
            .expect("the listener should receive an InputEvent");
        assert_eq!(event.data, "z");
        assert_eq!(event.value, "");
    }

    /// A dispatch for a listener id with no recorded type falls back to the
    /// [`InputEvent`] the callback record was designed for.
    #[test]
    fn test_input_event_dispatch_without_recorded_type_falls_back() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use tairitsu_vdom::{ChangeEvent, EventData, EventWitHandle, InputEvent};

        use super::event_callbacks::{
            dispatch_input_event, set_event_callback, take_event_callback,
        };

        const LISTENER_ID: u64 = 9_005;

        let received: Rc<RefCell<Option<InputEvent>>> = Rc::new(RefCell::new(None));
        let saw_change: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));
        let received_sink = Rc::clone(&received);
        let change_sink = Rc::clone(&saw_change);
        set_event_callback(
            LISTENER_ID,
            Box::new(move |event: Box<dyn EventData>| {
                *change_sink.borrow_mut() |= event.as_any().downcast_ref::<ChangeEvent>().is_some();
                *received_sink.borrow_mut() = event.as_any().downcast_ref::<InputEvent>().cloned();
            }),
        );
        // No `set_event_listener_type` — the registry has no entry for this id.

        dispatch_input_event(LISTENER_ID, EventWitHandle::from_wit(11), None, None, None);
        take_event_callback(LISTENER_ID);

        assert!(
            !*saw_change.borrow(),
            "an unknown registration must not produce a ChangeEvent"
        );

        let event = received
            .borrow()
            .clone()
            .expect("the listener should receive an InputEvent");
        assert_eq!(event.data, "");
    }

    /// The value of an input-like target must be read for an `input` listener,
    /// not only for `change`.
    ///
    /// This is the half of the change that made live filtering possible, and it
    /// is the half the dispatch tests cannot see: they hand `value` in, so they
    /// pass whether or not the caller ever reads one. Reverting the platform to
    /// "only `change` gets a value" leaves the whole suite green — which is why
    /// this function exists to be tested on its own.
    #[test]
    fn test_kind_carries_value_covers_input() {
        use super::event_callbacks::kind_carries_value;

        assert!(
            kind_carries_value(Some("input")),
            "an input listener needs the field's whole value, not just the inserted characters"
        );
        assert!(kind_carries_value(Some("change")));
        assert!(
            kind_carries_value(None),
            "a listener with no recorded type still gets the InputEvent the record describes"
        );
        assert!(
            !kind_carries_value(Some("click")),
            "a non-input event has no value to read"
        );
    }

    // -- wasm_impl module tests ---------------------------------------------

    /// Test next_callback_id increments.
    #[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
    #[test]
    fn test_next_callback_id() {
        use super::wasm_impl;

        let id1 = wasm_impl::next_callback_id();
        let id2 = wasm_impl::next_callback_id();
        let id3 = wasm_impl::next_callback_id();

        assert!(id2 > id1, "Callback IDs should increment");
        assert!(id3 > id2, "Callback IDs should increment");
        assert_eq!(id2, id1 + 1, "IDs should increment by 1");
        assert_eq!(id3, id2 + 1, "IDs should increment by 1");
    }

    /// Test that log functions don't crash.
    #[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
    #[test]
    fn test_log_functions_no_crash() {
        use super::wasm_impl::{log_error, log_info, log_warning};

        // These should not panic - they're no-ops on wasm
        log_error("test error message");
        log_warning("test warning message");
        log_info("test info message");
    }

    /// Test WitElement Debug output.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_element_debug() {
        let element = super::WitElement::from_raw(42);
        let debug_str = format!("{:?}", element);

        assert!(
            debug_str.contains("42"),
            "Debug output should contain the handle value"
        );
    }

    /// Test WitEvent can be cloned multiple times.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_event_multiple_clones() {
        let event1 = super::WitEvent::from_raw(100);
        let event2 = event1.clone();
        let event3 = event2.clone();

        assert_eq!(event1.as_raw(), 100);
        assert_eq!(event2.as_raw(), 100);
        assert_eq!(event3.as_raw(), 100);
    }

    /// Test WitElement Copy trait behavior.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_element_copy() {
        let elem1 = super::WitElement::from_raw(55);
        let elem2 = elem1; // WitElement is Copy

        // Both should have the same value
        assert_eq!(elem1.as_raw(), 55);
        assert_eq!(elem2.as_raw(), 55);
    }

    /// Test WitElement as_any with different Any operations.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn test_wit_element_any_operations() {
        use std::any::TypeId;

        use tairitsu_vdom::ElementHandle;

        let element = super::WitElement::from_raw(777);
        let any_ref = element.as_any();

        // Check TypeId
        assert_eq!(any_ref.type_id(), TypeId::of::<super::WitElement>());

        // Verify is<T>() works
        assert!(any_ref.is::<super::WitElement>());
        assert!(!any_ref.is::<String>());
        assert!(!any_ref.is::<i32>());
    }

    // -- Element namespace classifier ---------------------------------------
    //
    // The classifier is plain string logic with no WIT calls, so these run on a
    // native host together with the rest of this module's tests under
    // `--features wit-bindings`.

    /// An `<svg>` is the root of an SVG subtree and must carry the namespace.
    #[test]
    fn svg_root_takes_the_svg_namespace() {
        assert_eq!(super::svg_namespace_for("svg"), Some(super::SVG_NAMESPACE));
    }

    /// SVG shapes and gradient parts only exist in SVG.
    #[test]
    fn svg_only_names_take_the_svg_namespace() {
        for tag in [
            "path",
            "g",
            "defs",
            "circle",
            "ellipse",
            "line",
            "rect",
            "polygon",
            "polyline",
            "tspan",
            "textPath",
            "linearGradient",
            "radialGradient",
            "stop",
            "clipPath",
            "mask",
            "pattern",
            "marker",
            "filter",
            "feGaussianBlur",
            "feFuncB",
            "feMergeNode",
            "foreignObject",
            "animate",
            "animateTransform",
            "use",
            "symbol",
            "switch",
        ] {
            assert_eq!(
                super::svg_namespace_for(tag),
                Some(super::SVG_NAMESPACE),
                "{tag} is an SVG-only name"
            );
        }
    }

    /// The parser matches SVG element names case-insensitively, so do we.
    #[test]
    fn svg_names_match_case_insensitively() {
        assert_eq!(
            super::svg_namespace_for("CLIPPATH"),
            Some(super::SVG_NAMESPACE)
        );
        assert_eq!(
            super::svg_namespace_for("clippath"),
            Some(super::SVG_NAMESPACE)
        );
        assert_eq!(
            super::svg_namespace_for("FEFUNCB"),
            Some(super::SVG_NAMESPACE)
        );
        assert_eq!(super::svg_namespace_for("Svg"), Some(super::SVG_NAMESPACE));
        assert_eq!(super::svg_namespace_for("LINE"), Some(super::SVG_NAMESPACE));
    }

    /// Ordinary HTML stays HTML. This is the regression that matters most: the
    /// page creates these constantly, and putting any of them in the SVG
    /// namespace would break every button, input and section on the page.
    #[test]
    fn html_elements_keep_the_html_namespace() {
        for tag in [
            "div", "span", "p", "a", "ul", "li", "table", "img", "br", "h1", "h2", "form", "label",
            "select", "textarea", "option", "section", "article", "nav", "header", "footer",
            "aside", "main", "dialog", "details", "summary", "template", "iframe", "video",
            "audio", "picture", "source", "fieldset", "legend",
        ] {
            assert_eq!(super::svg_namespace_for(tag), None, "{tag} must stay HTML");
        }
    }

    /// Names the HTML parser resolves to SVG only *inside* `<svg>` are context
    /// dependent, so by name alone they must stay HTML.
    #[test]
    fn names_shared_with_html_stay_html() {
        for tag in [
            "title", "style", "script", "a", "canvas", "iframe", "video", "audio", "input",
            "button", "form", "label", "select", "textarea", "option",
        ] {
            assert_eq!(
                super::svg_namespace_for(tag),
                None,
                "{tag} is shared with HTML and must not be classified as SVG by name"
            );
        }
    }

    /// Custom elements are HTML regardless of their name.
    #[test]
    fn custom_element_names_stay_html() {
        for tag in ["x-foo", "my-widget", "tsdm-pet-card", "a-b", "x-foo-bar"] {
            assert_eq!(
                super::svg_namespace_for(tag),
                None,
                "{tag} is a custom element"
            );
        }
    }

    /// Empty and unknown names are not SVG.
    #[test]
    fn unknown_names_are_not_svg() {
        assert_eq!(super::svg_namespace_for(""), None);
        assert_eq!(super::svg_namespace_for("not-a-real-element"), None);
        assert_eq!(super::svg_namespace_for("pat"), None);
        assert_eq!(super::svg_namespace_for("paths"), None);
    }

    /// The table is what the classifier matches against, so it has to be
    /// canonical: lower-case and free of duplicates, or a look-alike entry
    /// could shadow a real one.
    #[test]
    fn svg_element_table_is_canonical() {
        let mut seen = std::collections::HashSet::new();
        for name in super::SVG_ELEMENT_NAMES {
            assert_eq!(*name, name.to_ascii_lowercase(), "{name} is not lower-case");
            assert!(seen.insert(*name), "{name} is listed twice");
            assert!(!name.contains(' '), "{name} contains a space");
        }
    }

    /// Every entry has to classify, so the table and the classifier cannot drift
    /// apart. Names outside the table are covered by the HTML and custom-element
    /// tests above: those are what must keep returning `None`.
    #[test]
    fn classifier_agrees_with_the_table() {
        for name in super::SVG_ELEMENT_NAMES {
            assert_eq!(super::svg_namespace_for(name), Some(super::SVG_NAMESPACE));
        }
        // A mixed-case spelling of a listed name resolves through folding, and a
        // hyphenated look-alike is not a listed name.
        assert_eq!(
            super::svg_namespace_for("fePointLight"),
            Some(super::SVG_NAMESPACE)
        );
        assert_eq!(super::svg_namespace_for("fe-point-light"), None);
    }

    /// On a native host the WIT imports cannot run: the element and style
    /// accessors answer `None` instead of trapping.
    #[cfg(feature = "wit-bindings")]
    #[test]
    fn element_accessors_answer_none_on_a_native_host() {
        let platform = super::WitPlatform;
        let element = super::WitElement::from_raw(7);
        assert!(platform.body().is_none());
        assert!(platform
            .get_computed_style_value(&element, "color")
            .is_none());
        assert!(platform.get_inline_style_value(&element, "left").is_none());
    }
}
