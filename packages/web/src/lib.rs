#[cfg(feature = "wit-bindings")]
pub mod batch_ops;
#[cfg(feature = "browser")]
pub mod browser;
#[cfg(all(feature = "router", feature = "wit-bindings", target_family = "wasm"))]
pub mod client_router;
#[cfg(feature = "wit-bindings")]
pub mod handle_cache;
#[cfg(feature = "wit-bindings")]
pub mod navigation;
pub mod patch_memo;
pub mod prelude;
#[cfg(feature = "router")]
pub mod router;
#[cfg(feature = "wit-bindings")]
pub mod runtime_integration;
#[cfg(feature = "ssr")]
pub mod ssr;
#[cfg(feature = "wit-bindings")]
pub mod wit_platform;

#[cfg(feature = "browser")]
pub use browser::BrowserPlatform;
#[cfg(feature = "wit-bindings")]
pub use navigation::{current_path, navigate, replace};
pub use prelude::*;
#[cfg(feature = "router")]
pub use router::*;
#[cfg(feature = "wit-bindings")]
pub use runtime_integration::init_runtime;
#[cfg(feature = "ssr")]
pub use ssr::SsrPlatform;
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub use wit_platform::prevent_event_default;
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub use wit_platform::{
    fetch_bytes, fetch_bytes_with_options, fetch_text, fetch_text_with_options,
};
#[cfg(feature = "wit-bindings")]
pub use wit_platform::{
    get_pathname, push_state, replace_state, WitElement, WitEvent, WitPlatform,
};
#[cfg(all(feature = "wit-bindings", target_family = "wasm"))]
pub use wit_platform::{ws_close, ws_connect, ws_send, WsConnection};
