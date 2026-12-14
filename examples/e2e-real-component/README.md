# e2e real component

The fixture behind `scripts/browser_e2e.py --scenario real-component` — the one
browser scenario whose component is **real**: a `wasm32-wasip2` guest whose WIT
world, `lifecycle.start` export and WIT platform all come from `tairitsu-web`,
built by the packager. Every other scenario in that harness boots a
hand-written JavaScript wrapper shaped like a component.

The whole app is one signal and one button, on purpose. The scenario asserts
exactly the two things a stub cannot fake:

| Surface | What it proves |
| --- | --- |
| `#real-title` / `#real-count` | the boot entry ran and the guest wrote the DOM through the WIT platform (first render) |
| `#real-increment` | clicking it sets the signal; the runtime re-renders, the differ patches, and `#real-count` changes in place (update round-trip) |

## Build and run

```bash
just browser-e2e-real           # from the repo root: builds the dist, runs the scenario
```

The scenario builds this crate through the packager CLI itself, so it needs the
full toolchain: cargo plus the `wasm32-wasip2` target, `jco` (pinned `^1.42`),
the emitted glue modules (`just glue-esm`) and the pinned WASI preview2-shim
(`@bytecodealliance/preview2-shim`, `^0.31`). A manual build is just

```bash
cargo run -p tairitsu-packager -- build --target component --debug
# -> ./dist (gitignored), a loadable page: index.html + boot.js + component-wrapper/
```

## Bootstrap order

`src/lib.rs` follows `docs/en/guides/migration/dioxus-to-tairitsu.md`: mount the
first render, hand that same root to `init_runtime`, then register the component
and seed it with the first vnode. The registration is what makes the signal read
inside a re-render a tracked dependency — reverse the order and the first frame's
signal belongs to a component that never renders again.
