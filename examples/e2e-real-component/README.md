# e2e real component

The fixture behind `scripts/browser_e2e.py --scenario real-component` — the one
browser scenario whose component is **real**: a `wasm32-wasip2` guest whose WIT
world, `lifecycle.start` export and WIT platform all come from `tairitsu-web`,
built by the packager. Every other scenario in that harness boots a
hand-written JavaScript wrapper shaped like a component.

The whole app is one signal and one button, on purpose. The scenario asserts
these DOM surfaces:

| Surface | What it proves |
| --- | --- |
| `#real-title` / `#real-count` | the boot entry ran and the guest wrote the DOM through the WIT platform (first render) |
| `#real-increment` | clicking it sets the signal; the runtime re-renders, the differ patches, and `#real-count` changes in place (update round-trip) |

These are DOM assertions, and a hand-written stub can satisfy them (measured:
a ~30-line stub that renders the same markup and patches the counter on click
passes all of them). What makes the lane real is the build: the dist comes from
the packager. The scenario pins that too, from two sides: shirabe's network log
(CDP-side, unforgeable by page script) must hold a **200** response for the
same-origin `<stem>.core.wasm`, and the page's own timeline must report that
entry with the core module's real byte count. A 404 on the right file name fails
the first, a forged timeline fails it too, and a root `<stem>.wasm` fetch
satisfies neither. That pins the *load*, not instantiation: instantiation is only
demonstrable from behaviour, and the update round-trip is that demonstration.

## Build and run

```bash
just browser-e2e-real           # from the repo root: builds the dist, runs the scenario
```

The scenario builds this crate through the packager CLI itself, so it needs the
full toolchain: cargo plus the `wasm32-wasip2` target, `jco` (pinned `^1.42`),
the emitted glue modules (`just glue-esm`) and the pinned WASI preview2-shim
(`@bytecodealliance/preview2-shim`, `^0.31`).

When no packager binary is found, the scenario builds one with
`cargo build -p tairitsu-packager --no-default-features --features cli` —
deliberately **not** the default feature set. `default` pulls `dev-server` ->
`ssr` -> `tairitsu-ssr`, which does not compile against the wasmtime 48 line
(its build-script stubs return `anyhow::Error` where wasmtime 48 has its own
`Error` type), so a default-features CLI build fails before it reaches any
component. `cli` alone carries the whole `build --target component` path; it
only drops dev-server, debug-browser, vtty, visual-diff and SSR pre-rendering,
none of which this fixture needs. Set `TAIRITSU_PACKAGER_BIN` to reuse an
existing binary instead. A manual build is just

```bash
cargo run -p tairitsu-packager --no-default-features --features cli -- \
    build --target component --debug
# -> ./dist (gitignored), a loadable page: index.html + boot.js + component-wrapper/
```

## Bootstrap order

`src/lib.rs` registers the component **first**, renders the first frame *inside*
it, and only then mounts:

1. `use_component(app)` — the component exists;
2. `with_component(component_id, app)` — the first frame is rendered while that
   component is active, so `use_signal`'s hook slot exists **and** the signal
   carries the component id its `set` marks dirty;
3. `mount_vnode_to_app(first.clone())` → `init_runtime(root)` — `mount_vnode_to_app`
   returns the element it mounted, and every later patch is addressed from that
   same root;
4. `store_initial_vnode(component_id, first)` — that frame becomes the baseline
   the next render diffs against.

This is the order issue #234 corrects `docs/en/guides/migration/dioxus-to-tairitsu.md`
to. That document's minimal example on `master` is a third shape, not this one:
it mounts a bare `Signal`-in-`App` frame and **never registers a component at all**
(zero `use_component` calls), so the frame's signal belongs to no component and a
click updates state nothing re-renders. This fixture used that shape first; the
scenario measured `#real-count` staying at `0` after a click, and the order above
is what fixed it. Since issue #234 is still open, the doc is the thing that needs
the fix, not this fixture.

## Resource-hooks consumer seam

`tairitsu-web`'s `consumer-resource-hooks` feature forwards the world's exported
`resource-hooks` interface to three C symbols the consuming component defines
(`tairitsu_component_resource_rewrite`, `..._provide`, `..._clear`), the same
way `lifecycle.start` calls `tairitsu_component_bootstrap`. This fixture carries
a minimal consumer behind its own opt-in feature of the same name; it stays off
by default so the real-component scenario still exercises `tairitsu-web`'s
no-op arm, and the symbols copy each payload into a small in-memory table
instead of loading resources.

```bash
# Consumer half: compiles the three C symbols and their forwarding seam.
cargo build -p tairitsu-e2e-real-component --target wasm32-wasip2 --features consumer-resource-hooks
cargo test -p tairitsu-e2e-real-component --features consumer-resource-hooks --lib
```
