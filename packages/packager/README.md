# tairitsu-packager

Build tooling and packaging for Tairitsu WASM applications.

## Overview

`tairitsu-packager` provides the CLI and build system for compiling, bundling, and deploying Tairitsu applications.

## CLI Commands

### Build

Compile your Tairitsu application:

```bash
tairitsu build
```

Options:

- `--release`: Build with optimizations
- `--target`: Specify target directory
- `--features`: Enable cargo features

### Doctor

Check your development environment:

```bash
tairitsu doctor
```

Checks for:

- Rust toolchain
- WASM target
- WIT dependencies
- Browser glue setup

### Init

Create a new Tairitsu project:

```bash
tairitsu init my-app
cd my-app
```

### Dev

Run development server:

```bash
tairitsu dev
```

Features:

- Hot module reloading
- Fast rebuilds
- Local development server

## Configuration

Configuration is loaded from `tairitsu.toml`:

```toml
[package]
name = "my-app"
version = "0.1.0"

[build]
target = "wasm32-wasip2"
features = ["wit-bindings"]

[dev]
port = 8080
hot_reload = true

[assets]
# Static files to include
styles = ["styles/**/*.css"]
scripts = ["scripts/**/*.js"]
```

## Build Process

1. **Compilation**: Rust code compiled to WASM component
2. **WIT Generation**: WIT bindings generated from WIT files
3. **Bundling**: Assets and styles bundled together
4. **Optimization**: WASM optimized for size and performance
5. **Output**: Ready-to-deploy application

## Output Structure

```mermaid
graph TD
    ROOT["target/ — resolved Cargo target dir (default)"] --> WIT["tairitsu-wit/ — WIT package cache"]
    ROOT --> ICON["tairitsu-cache/icons/ — resolved icon set cache"]
    PROJECT["<project>/target/ — project-local build input"] --> GEN["tairitsu/generated/hikari_icons.rs — compiled into the consumer, never relocated"]
    ROOT --> REL["release/ — Compiled WASM"]
    ROOT --> DIST["dist/ — Production bundle"]
    REL --> RW["app.wasm"]
    REL --> RJ["app.js"]
    REL --> RH["index.html"]
    DIST --> DA["assets/"]
    DIST --> DW["app.wasm"]
    DA --> DC["styles.css"]
    DA --> DS["scripts.js"]
```

`tairitsu-wit/` and `tairitsu-cache/` live under the resolved Cargo target
directory. Two anchoring rules decide what "resolved" means, matching what
cargo itself would do for the command in question:

- **the compiled wasm** is read from wherever the adjacent `cargo build`
  writes it, so the probe runs in the caller's working directory and picks
  up `.cargo/config.toml` from there upwards (as `cargo build` does);
- **the WIT and icon caches** are a property of the project, so their probe
  runs inside the project directory you name — a `[build] target-dir` there
  wins over another project's config in the caller's cwd.

`tairitsu/generated/hikari_icons.rs` deliberately stays under
`<project>/target/`: it is compiled into the consumer through
`TAIRITSU_ICONS_RS`, so it is build input rather than cache.

## Features

### Style Injection

Automatic CSS injection from Rust:

```rust
// In your component
let styles = tairitsu_style::css!(
    ".container { background: blue; }"
);
```

### Resource Indexing

Automatic asset discovery and bundling:

- Images
- Fonts
- Static files
- Data files

### SSR/SSG

Support for server-side rendering and static site generation.

## Advanced Usage

### Custom Build Steps

Define custom build commands in `tairitsu.toml`:

```toml
[build.custom]
pre-build = ["npm run generate-assets"]
post-build = ["npm run optimize"]
```

### Environment Variables

```bash
export TAIRITSU_WIT_REGISTRY="https://my-registry.com"
export TAIRITSU_WIT_OFFLINE="1"
# Cargo target directory: the packager reads the compiled wasm from here.
# Leave it unset and the packager asks `cargo metadata` for the project's
# target directory instead (so `[build] target-dir` in `.cargo/config.toml`
# counts, relative values too), falling back to <workspace>/target only when
# that probe is unavailable. An EMPTY value is not a valid setting: cargo
# refuses it outright, so the build fails before any of this runs — unset the
# variable rather than exporting "". The WIT and hikari icon caches anchor
# inside the project directory instead (see the two anchoring rules above),
# and `HIKARI_ICONS_CACHE` can move the icon cache out of it entirely; the
# generated `hikari_icons.rs` deliberately stays under
# <project>/target/tairitsu/generated (it is compiled into the consumer, not a
# rebuildable cache). `output-dir` is unaffected.
export CARGO_TARGET_DIR="/path/to/target"
# Explicit icon-cache root (non-empty only; unset otherwise). Use it to
# share one downloaded icon set across projects instead of keeping the
# per-project cache under the resolved target directory.
export HIKARI_ICONS_CACHE="/mnt/cache/tairitsu-icons"
tairitsu build
```

## Testing

The crate's Rust tests run with:

```bash
cargo test -p tairitsu-packager
```

The browser-free half of the packager's JavaScript contract (boot runtime and wrapper loader) has
its own lane:

```bash
node --experimental-strip-types --test "packages/packager/test/*.test.ts"
```

`just packager-js-test` runs that lane plus `scripts/browser_e2e.py --self-check`; the browser
lane itself (shirabe + a Chromium binary) is documented under
[Build, Test, and Release](../../docs/en/guides/build-test-release.md#browser-lanes).

### Metadata timeout tests are unix-only

The packager bounds every `cargo metadata` probe with a 10-second ceiling (`METADATA_TIMEOUT`):
the component build's workspace/target lookup fails with a clear error instead of hanging on a
wedged cargo, while the cache-root probes fall back. Two tests pin that ceiling:
`a_metadata_document_past_its_timeout_is_refused` and
`a_metadata_probe_past_its_timeout_reports_none` (both in `src/utils/target_dir.rs`). They write a
fake `cargo` with a `#!/bin/sh` shebang that records it ran and then sleeps, so both are
`#[cfg(unix)]`: on Windows they are not compiled, and the timeout behavior has no Windows
coverage. Closing that gap needs either a Windows CI runner for `cargo test -p tairitsu-packager`
or a cross-platform fake `cargo` (a compiled helper / `.exe` shim instead of the shell script);
the production path is platform-neutral, only the fixture is unix-only.

## Troubleshooting

### Build Errors

If build fails, try:

```bash
tairitsu doctor
tairitsu clean
tairitsu build
```

### WIT Resolution Issues

Clear the WIT cache (under the resolved Cargo target directory; `target/` when
that is the default):

```bash
rm -rf target/tairitsu-wit
tairitsu build
```

## See Also

- [Build Guide](../../docs/en/guides/build-test-release.md): Detailed build instructions
- [WIT Pipeline](../../docs/en/system/wit-pipeline.md): WIT generation process
- [Deployment](../../docs/en/guides/getting-started.md#deploying-to-a-registry): Deploying your app
