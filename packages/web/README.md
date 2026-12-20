# tairitsu-web

Web platform implementations and browser integration for Tairitsu.

## Overview

`tairitsu-web` provides platform implementations for running Tairitsu applications in web browsers.
There is one browser backend: `WitPlatform`, backed by the WebAssembly Component Model. The
earlier wasm-bindgen/web-sys path no longer exists.

## Platform Implementations

### WitPlatform

WIT-backed platform using the WebAssembly Component Model.

**Features:**

- Type-safe WIT bindings
- Opaque handle pattern (u64)
- Efficient handle caching
- Batch DOM operations

**Target:** `wasm32-wasip2`

```rust
use tairitsu_web::WitPlatform;

let platform = WitPlatform::new()?;
platform.mount_vnode_to_app(&vnode)?;
```

### BrowserPlatform

Placeholder platform implementation, gated on the `browser` feature. It does **not** use web-sys:
callbacks run immediately and geometry returns a default rect. It exists so non-browser code has
something to link against, not as a second backend.

## Modules

### wit_platform

WIT-backed platform implementation with:

- Opaque handles (`WitElement`, `WitEvent`)
- Handle caching for performance
- Event callbacks
- Style operations

### handle_cache

Performance optimization for caching DOM handles:

- Style handle caching
- Cache statistics
- Thread-local storage

### batch_ops

Batch DOM operations for performance:

- Group style updates
- Group attribute updates
- Reduce WIT round-trips

### router

File-system based routing:

- Static routes
- Dynamic routes (`:id`)
- Wildcard routes (`*`)
- Middleware support

### i18n

Internationalization support:

- Multi-language resources
- Context-based translation
- Pluralization

## Feature Flags

- `wit-bindings`: Enable WIT platform (default for wasm32-wasip2)
- `consumer-resource-hooks`: Forward the exported `resource-hooks` interface to
  three consumer-defined C symbols instead of the no-op default (see below)
- `browser`: Enable direct browser platform
- `ssr`: Enable SSR platform
- `router`: Enable routing module
- `i18n`: Enable i18n module

### Consuming the `resource-hooks` exports

The `browser-full` world exports the `resource-hooks` interface
(`resource-rewrite`, `resource-provide`, `resource-clear`): the page installs a
URL mirror rule, hands over local bytes, or drops a copy, and a consuming
component's resource loader reads them. `tairitsu-web`'s `BrowserComponent`
owns the world's `export!`, so a consuming component cannot implement the
interface's `Guest` trait itself (both the trait and `BrowserComponent` are
foreign, so the orphan rule refuses the impl) and cannot export the three
functions again under their world names (`duplicate symbol` at the wasm link).

`consumer-resource-hooks` (off by default) turns `BrowserComponent`'s `Guest`
implementation from the no-op default into a forwarding seam, shaped like the
`tairitsu_component_bootstrap` entry: the consuming component defines three C
symbols, and the seam calls them with the canonical-ABI payload already lowered
to `(ptr, len)` pairs. tairitsu owns the canonical ABI; the consumer does not
hand-roll it.

| WIT export | C symbol the consuming component defines |
| --- | --- |
| `resource-rewrite(from, to)` | `tairitsu_component_resource_rewrite(from_ptr, from_len, to_ptr, to_len)` |
| `resource-provide(url, bytes)` | `tairitsu_component_resource_provide(url_ptr, url_len, bytes_ptr, bytes_len)` |
| `resource-clear(url) -> bool` | `tairitsu_component_resource_clear(url_ptr, url_len) -> i32` (`0` = false, non-zero = true) |

All three symbols are required when the feature is on; a missing one fails the
wasm link, as a missing `tairitsu_component_bootstrap` does. The contract:

- every pointer is valid only for the call — copy what you keep, never retain
  it;
- `len == 0` is an empty string/list; the seam may hand over a dangling aligned
  pointer for it, which must not be dereferenced;
- the `%from`, `to`, and `url` payloads are already UTF-8 when the seam hands
  them over (`wit-bindgen` decoded the canonical-ABI `string`); a consumer that
  still validates with `str::from_utf8` must drop the call silently on failure —
  return without installing, and answer `0` from `resource_clear` — instead of
  panicking across the component boundary;
- the bytes argument of `resource-provide` is a `list<u8>`: arbitrary binary,
  no UTF-8 check.

```rust
#[unsafe(no_mangle)]
pub extern "C" fn tairitsu_component_resource_rewrite(
    from_ptr: *const u8,
    from_len: usize,
    to_ptr: *const u8,
    to_len: usize,
) {
    // Copy both strings, validate UTF-8, then install the rule in the
    // component's resource loader.
}
```

`examples/e2e-real-component` keeps a complete minimal consumer behind its own
opt-in `consumer-resource-hooks` feature, which enables
`tairitsu-web/consumer-resource-hooks` and defines the three symbols.

## Usage

### Basic Setup

```rust
use tairitsu_web::WitPlatform;
use tairitsu_vdom::VNode;

#[no_mangle]
pub extern "C" fn run() {
    let platform = WitPlatform::new().unwrap();
    let vnode = render_app();
    platform.mount_vnode_to_app(&vnode).unwrap();
}
```

### Event Handling

```rust
use tairitsu_vdom::MouseEvent;

button {
    onclick: |e: MouseEvent| {
        println!("Clicked at: {}, {}", e.client_x, e.client_y);
    },
    "Click me"
}
```

### Styling

```rust
use tairitsu_style::{Classes, Style};

div {
    class: Classes::from(["container", "active"]),
    style: Style::new()
        .background("blue")
        .color("white")
        .padding("10px"),
    "Styled content"
}
```

## Performance

The web package includes several performance optimizations:

1. **Handle Caching**: Reduces WIT calls for repeated style operations
2. **Batch Operations**: Groups DOM updates for efficiency
3. **Opaque Handles**: Lightweight u64 references instead of complex objects
4. **Event Delegation**: Efficient event handling

## See Also

- [tairitsu-vdom](../vdom/): Virtual DOM implementation
- [tairitsu-hooks](../hooks/): Reactive state management
- [tairitsu-browser-worlds](../browser-worlds/): WIT definitions
- [tairitsu-browser-glue](../../browser-glue/): Browser runtime host
