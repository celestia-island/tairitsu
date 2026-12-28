# Tairitsu Build System
#
# Usage:
#   just <recipe>        - Run specified recipe
#   just --list          - List all available recipes
#   just --summary       - Briefly list all recipe names
#
# Main tasks:
#   just build           - Build everything (Release)
#   just init            - Install JS dependencies (auto-detects pnpm/yarn/npm)
#   just build           - Build everything (Release, runs init first)
#   just build-dev       - Build everything (Debug, runs init first)
#   just test            - Run all checks (check + clippy + examples verification)
#   just fmt             - Format code
#   just clippy          - Run Clippy checks
#   just clean           - Clean build artifacts
#   just install-packager- Install tairitsu CLI to ~/.cargo/bin
#
# WIT generation (W3C WebIDL → WIT):
#   just wit-gen         - Full pipeline: fetch 50 specs + generate 18 domain WIT files
#   just wit-stats       - Show per-domain interface coverage statistics
#   just gen-wit-all     - Alternative pipeline (simpler, fewer specs, idl-cache/)

set shell := ["bash", "-c"]
# Windows: PowerShell (the 5.1 floor ships with every Windows; pwsh 7 is
# NOT assumed). Linewise recipes must stay PS-5.1-safe: no `&&` chains,
# `cd X; cmd` instead of `cd X && cmd`. Bash-only recipes use
# [script('bash')] and need Git Bash (or WSL) when actually run.
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command", "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $PSDefaultParameterValues['*:Encoding']='utf8';"]
set unstable
set lists

# Repo definitions override the shared template's (imported above).
set allow-duplicate-recipes
set allow-duplicate-variables

# Shared celestia-devtools recipes — NOT in git. Stage with: just fetch.
# `import?` silently skips when absent, so this justfile parses pre-fetch.
import? "./.just/celestia-devtools.just"

# Python interpreter — Windows ships as 'python', Unix as 'python3'
python := if os_family() == "windows" { "python" } else { "python3" }

# Default: show help information
default:
    @just --list

# ------
# Tool installation and initialization
# ------

# Install required Rust toolchain components
install-tools:
    rustup target add wasm32-wasip2
    rustup component add rustfmt
    rustup component add clippy
    {{python}} scripts/download_wasi_adapters.py

# Build browser-glue runtime bundle (IIFE for HTML <script> tag)
build-glue-runtime: glue-esm
    mkdir -p packages/browser-glue/dist
    npx esbuild packages/browser-glue/src/runtime/index.ts --bundle --outfile=packages/browser-glue/dist/runtime.js --format=iife --platform=browser

# W5: the interface modules the jco wrapper imports (`@tairitsu-glue/<name>`
# rewritten to `../glue/<name>.js`) are REAL ESM files emitted at build time.
# Without them the packager refuses to build (no glue = a page that cannot
# instantiate).
glue-esm:
    node --experimental-strip-types packages/browser-glue/scripts/emit-glue-esm.ts

# Install tairitsu-packager CLI binary (tairitsu)
install-packager: (build-glue-runtime)
    cargo build --release --package tairitsu-packager
    {{python}} scripts/install_packager.py

# Development environment setup (install tools and build)
setup: install-tools init
    cargo build --release --all

# ------
# JS / Node dependency initialization
# ------

# Install Node.js dependencies for packages/npm/celestia-tairitsu-web-glue (auto-detects pnpm/yarn/npm)
init:
    {{python}} scripts/init_browser_glue.py

# ------
# Cleanup tasks
# ------

# Clean all build artifacts
clean:
    cargo clean

# Clean the downloaded WebIDL cache (forces re-fetch on next wit-gen)
clean-idl-cache:
    @{{python}} scripts/clean_idl_cache.py

# ------
# Build tasks
# ------

# Build everything (Debug mode)
# Build everything. Release by default; `--dev` for debug, `--clean` to clean first.
build *FLAGS='':
    just init
    just _build ":" "cargo build --all" "cargo build --release --all" {{FLAGS}}

# Build simple example WASM module
build-simple-wasm:
    @echo "Building simple example WASM..."
    cargo build --target wasm32-wasip2 --release --package tairitsu-example-wit-native-simple --lib

# Build macro example WASM module
build-macro-wasm:
    @echo "Building macro example WASM..."
    cargo build --target wasm32-wasip2 --release --package tairitsu-example-wit-native-macro --lib

# ------
# Run examples
# ------

# Run simple demo (trait-based composable WIT interfaces)
run-simple-demo:
    @echo "Running simple demo..."
    cargo run --package tairitsu-example-wit-native-simple --bin simple-demo

# Run macro demo (macro-generated WIT interfaces)
run-macro-demo:
    @echo "Running macro demo..."
    cargo run --package tairitsu-example-wit-native-macro --bin macro-demo

# Run dynamic advanced demo (RON + complex types)
run-dynamic-advanced:
    @echo "Running dynamic advanced example..."
    cargo run --package tairitsu-example-wit-dynamic-advanced --bin dynamic-advanced-demo

# ------
# Test tasks
# ------

# Run all unit tests
test-unit:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Running unit tests..."
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    cargo test --workspace --lib

# Run all unit tests with dynamic feature
test-unit-dynamic:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Running unit tests with dynamic feature..."
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    cargo test --workspace --lib --features dynamic

# Run integration tests
test-integration:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Running integration tests..."
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    cargo test --package tairitsu --test integration_test --features dynamic

# Build all WASM components for testing
build-test-wasm:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Building test WASM components..."
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Building wit-native-simple WASM..."
    cargo build --target wasm32-wasip2 --release --package tairitsu-example-wit-native-simple --lib
    @echo "Building wit-native-macro WASM..."
    cargo build --target wasm32-wasip2 --release --package tairitsu-example-wit-native-macro --lib
    @echo "✅ All test WASM components built"

# Run full test suite (unit + integration + WASM)
test-full: build-test-wasm test-unit test-unit-dynamic test-integration
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "✅ Full test suite completed!"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"

# Run all checks (cargo check + run examples)
#
# The three bootstrap-order recipes are dependencies (not body steps) so that
# `just test` — what .github/workflows/test.yml runs — reaches the gate, the
# real-just integration test and the example's behavioural pin. Wiring into
# `ci` alone would leave all three unrun on GitHub; the gate refuses either
# closure losing any of the three.
test: bootstrap-order-check bootstrap-order-wiring-test bootstrap-order-example-test npm-glue-test
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Running comprehensive checks..."
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Step 1/9: Checking code compilation..."
    cargo check --workspace --all-targets
    @echo "✅ Check passed"
    @echo ""
    @echo "Step 2/9: Running compile-time demo..."
    cargo run --package tairitsu-example-wit-compile-time --bin compile-time-demo
    @echo "✅ Compile-time demo passed"
    @echo ""
    @echo "Step 3/9: Running runtime demo..."
    cargo run --package tairitsu-example-wit-runtime --bin runtime-demo
    @echo "✅ Runtime demo passed"
    @echo ""
    @echo "Step 4/9: Running dynamic advanced demo..."
    cargo run --package tairitsu-example-wit-dynamic-advanced --bin dynamic-advanced-demo
    @echo "✅ Dynamic advanced demo passed"
    @echo ""
    @echo "Step 5/9: Building simple WASM module..."
    cargo build --target wasm32-wasip2 --release --package tairitsu-example-wit-native-simple --lib
    @echo "✅ Simple WASM built"
    @echo ""
    @echo "Step 6/9: Running simple WASM host..."
    cargo run --package tairitsu-example-wit-native-simple --bin simple-wasm-host
    @echo "✅ Simple WASM host passed"
    @echo ""
    @echo "Step 7/9: Building macro WASM module..."
    cargo build --target wasm32-wasip2 --release --package tairitsu-example-wit-native-macro --lib
    @echo "✅ Macro WASM built"
    @echo ""
    @echo "Step 8/9: Running macro WASM host..."
    cargo run --package tairitsu-example-wit-native-macro --bin macro-wasm-host
    @echo "✅ Macro WASM host passed"
    @echo ""
    @echo "Step 9/9: Running unit tests..."
    cargo test --workspace --lib --features dynamic
    @echo "✅ Unit tests passed"
    @echo ""
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "✅ All checks passed successfully!"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"

# ------
# Code quality checks
# ------

# Run Clippy linter (requires clippy component)
clippy:
    @echo "Running Clippy..."
    cargo clippy --workspace --all-targets -- -D warnings

# Run formatting check
# NOTE: no `--all` — in a virtual workspace `cargo fmt` formats every member,
# but `--all` would additionally walk path dependencies (e.g. the local
# `../kou` dev override) and rewrite / fail on sibling repos outside this tree.
fmt-check:
    @echo "Checking code formatting..."
    cargo fmt -- --check

# Format all code
# (no `--all`: see fmt-check — avoids traversing path deps like ../kou)
fmt:
    just fmt-toml
    cargo fmt
    python3 scripts/enforce_use_groups.py

# Gate: the wasip2 delivery closure must carry no bindgen family and no chrono.
# `Cargo.lock` is target-independent, so a manifest that adds `web-sys` under
# `cfg(target_os = "unknown")` is invisible in the lock and compiles fine for
# wasm32-wasip2 — without this, re-adding the retired edge breaks nothing.
#
# `--strict` makes "could not locate the hikari workspace" a failure instead of
# a loud warning. Run it by hand when a verdict on the hikari entry is required.
# The entry needs a hikari checkout; it is found via `HIKARI_MANIFEST_DIR`, else
# the `../hikari` sibling (plain side-by-side layout), else — only from a
# `_worktree/<repo>/<slug>` checkout — the climb to `<workspace>/hikari`. Note
# this gate is a **local / pre-merge** lane: no workflow in
# `.github/workflows/` invokes it — `test.yml` runs `just test`, which is not
# this recipe — so the strict verdict is a human step, not a CI status check.
wasip2-closure-check:
    {{python}} scripts/check_wasip2_closure.py --check

# Build the MoonBit example component and compare it against the matrices
# recorded from hikari's Rust counterpart.
#
# Local lane only: it needs the MoonBit toolchain, `wit-bindgen`, `wasm-tools`
# and `jco`, none of which this repository pins. `ci` does not call it — run it
# by hand after touching the pipeline or the example.
moonbit-qr-example:
    rm -rf target/moonbit-qr
    {{python}} scripts/moonbit_component.py build \
        --wit examples/moonbit-qr/wit/qr.wit --world qr \
        --out target/moonbit-qr \
        --impl examples/moonbit-qr/impl \
        --dep allenli178/moon-qrcode@0.2.0 --clean
    rm -rf target/moonbit-qr-js
    jco transpile target/moonbit-qr/qr.component.wasm -o target/moonbit-qr-js
    {{python}} examples/moonbit-qr/verify.py --js target/moonbit-qr-js/qr.component.js

# Exercise the escape stage on identifiers the compiler actually refuses. The QR
# example contains none of them, so without this the pipeline's headline
# behaviour ("ask the compiler, rewrite what it refused") has no end-to-end run.
# Both shapes are covered: interface members, and a world-level export, which is
# the one the extractor missed entirely in the first version.
moonbit-reserved-example:
    rm -rf target/moonbit-reserved target/moonbit-reserved-world target/moonbit-reserved-record
    {{python}} scripts/moonbit_component.py build \
        --wit examples/moonbit-reserved/wit/probe.wit --world probe \
        --out target/moonbit-reserved --clean
    {{python}} scripts/moonbit_component.py build \
        --wit examples/moonbit-reserved/wit/world-export.wit --world probe \
        --out target/moonbit-reserved-world \
        --impl examples/moonbit-reserved/impl --clean
    {{python}} scripts/moonbit_component.py build \
        --wit examples/moonbit-reserved/wit/record-field.wit --world probe \
        --out target/moonbit-reserved-record \
        --impl examples/moonbit-reserved/impl --clean

# CI checks (format check + clippy + test)
ci: wit-sync-check wit-surface-check wit-ops-check wit-arity-check wit-parse-check wit-generator-check wit-header-test wit-generation-test bootstrap-order-check bootstrap-order-wiring-test bootstrap-order-example-test wasip2-closure-check browser-glue-test npm-glue-test host-client-test packager-js-test fmt-check clippy test
    @echo "✅ CI checks passed"

# ------
# Watch tasks (using cargo-watch)
# ------

# Watch code changes and auto-check (using cargo-watch)
watch:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Watching for changes..."
    @echo "Press Ctrl+C to stop"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @{{ if which("cargo-watch") != "" { "cargo watch -x check" } else { "echo '[HINT] Install cargo-watch: cargo install cargo-watch'" } }}

# ------
# Web development
# ------

# Development mode for website
#   just dev                  - Blocking foreground with hot-reload
#   just dev --daemon         - Start/restart daemon (non-blocking)
#   just dev --daemon --debug - Start daemon + debug API server (port 3001)
#   just dev --daemon stop    - Stop daemon
[script('python')]
dev *FLAGS="":
    import shutil, subprocess, sys

    def run(cmd):
        rc = subprocess.run(cmd).returncode
        if rc != 0:
            sys.exit(rc)

    flags = "{{FLAGS}}".split()
    if not shutil.which("tairitsu"):
        print("  Building tairitsu CLI...")
        subprocess.run(["cargo", "build", "--release", "--package", "tairitsu-packager"],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    proc = subprocess.run(["tairitsu", "--manifest-path", "Cargo.toml", "dev", "--port", "3000", "--watch"] + flags,
                          cwd="examples/website")
    sys.exit(proc.returncode)

# Dev server with debug/inspection API for agent automation
dev-debug *FLAGS="":
    cd examples/website; tairitsu --manifest-path Cargo.toml dev --port 3000 --watch --daemon --debug {{FLAGS}}

# Build web demo for production (using tairitsu-packager + CDN demo)
[script('python')]
build-web: init
    import shutil, subprocess, sys

    def run(cmd):
        rc = subprocess.run(cmd).returncode
        if rc != 0:
            sys.exit(rc)

    print("Building website demo with tairitsu-packager...")
    if not shutil.which("tairitsu"):
        run(["cargo", "build", "--release", "--package", "tairitsu-packager"])
        run(["{{python}}", "scripts/install_packager.py"])
    run(["tairitsu", "--manifest-path", "examples/website", "build", "--release"])
    print("Building CDN modular demo...")
    run(["{{python}}", "scripts/build_cdn_demo.py", "--dist", "target/tairitsu-dist"])

# Serve web demo (production build)
serve-web: build-web
    @echo "Serving production build..."
    @{{python}} -m http.server 3001 --directory examples/website/dist

# ------
# WIT generation — W3C WebIDL → WIT interface pipeline
# ------

# Fetch WebIDL specs from w3c/webref + generate WIT (full pipeline)
# Requires internet access on the first run; subsequent runs use the cached files.
# Cached WebIDL: target/tairitsu-wit/webidl-cache/  (git-ignored)
# Generated WIT: packages/browser-worlds/wit/generated/  (committed to git)
wit-gen:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "WIT generation pipeline (WebIDL → WIT)"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    {{python}} scripts/gen_wit_from_webidl.py
    {{python}} scripts/sync_wit.py

# Regenerate the publishing copies of the composed WIT tree (web + ssr) from the
# single source in packages/browser-worlds/wit/composed/.
wit-sync:
    {{python}} scripts/sync_wit.py

# Gate: every crate's composed WIT must be byte-identical to the single source.
wit-sync-check:
    {{python}} scripts/sync_wit.py --check

# Gate: the generator's export-only contract matches the world it ships.
wit-generator-check:
    {{python}} scripts/check_wit_generator.py --check

# Gate: the generated WIT header is a function of the corpus, not of the clock.
# The only consumer of the header is the committed tree itself, so nothing else
# can notice when it stops being reproducible; `check_wit_generator.py` pins the
# export-only contract and every byte gate regenerates all copies in one run, so
# a wall-clock stamp would pass all of them. This is the test that reds on it.
wit-header-test:
    {{python}} -m pytest scripts/test_wit_generation.py -q -k GeneratedHeader

# Gate: the FULL WIT generator suite (the header class above is one slice of
# it). Pure string-manipulation fixtures — offline and sub-second. Wired into
# `just ci` and the wit-sync workflow so the suite stops being
# human-enforced only (#247); `scripts/requirements-dev.txt` pins pytest.
wit-generation-test:
    {{python}} -m pytest scripts/test_wit_generation.py -q

# Gate: the bootstrap order the guides teach must stay the order the example
# runs — use_component, then the first frame inside with_component, then
# init_runtime, then store_initial_vnode. Render the first frame BEFORE the
# component is registered and every use_signal of that frame binds to a
# throwaway component: later `set` calls then mark a component nothing renders,
# and the update disappears with no error. The behaviour is pinned by
# `cargo test -p tairitsu-website --test bootstrap_order`; this gate pins the
# docs to the same order (and refuses a corpus that silently shrinks).
bootstrap-order-check:
    cargo run --quiet --package tairitsu-bootstrap-order -- --check

# The wiring gate reads the justfile through `just --dump --dump-format json`.
# This integration test runs the real binary against the real just, so it is
# ignored for plain `cargo test` (which must pass before just is installed) and
# is run explicitly here by `just ci` (GitHub CI installs just via setup-just).
bootstrap-order-wiring-test:
    cargo test --package tairitsu-bootstrap-order --test just_dump -- --ignored

# The behaviour behind the gate. `bootstrap-order-check` compares call
# sequences in the source and the docs; only running the example shows that a
# first-frame `use_signal` binds to the app's component (#217), and that is
# what `examples/website/tests/bootstrap_order.rs` proves. The file had no
# automatic caller (#236): `test` compiles `tests/` (step 1/9,
# `--all-targets`) but its step 9/9 runs `--lib` only. This recipe is the
# caller, a dependency of `test` and `ci` like the two above.
#
# MUT:example-test-entry-runs-the-pin — a red assertion in
# examples/website/tests/bootstrap_order.rs reddens this recipe: with
# `assert_eq!(host.mounts.get(), 2)` in place of its `1`, `just
# bootstrap-order-example-test` exits 101 on
# `the_first_frame_renders_once_and_mounts_once ... FAILED` (`left: 1`,
# `right: 2`).
#
# MUT:example-test-body-pin — `wiring.rs` pins this recipe's body command
# (`cargo test --package tairitsu-website --test bootstrap_order`) as a shell
# statement of its own: replacing the body with `echo ok`, echoing the
# command, or chaining it with `|| true` reddens `just bootstrap-order-check`.
#
# .github/workflows/test.yml strips `examples/website` out of the workspace
# before `just test` (step `Remove e2e/website from workspace and local
# patches`; #236 names the example's hikari git dependency as the reason), and
# `cargo test -p tairitsu-website` cannot find a package that is not there.
# Only that exact state skips, loudly: the package missing from
# `cargo metadata --no-deps`.
# Wherever it is a workspace member — a full checkout, `just ci` — the test
# runs and its exit code is the recipe's.
#
# MUT:example-test-skip-is-narrow — with the `"examples/website"` member line
# removed from Cargo.toml (the strip test.yml applies) the recipe prints the
# SKIP line and exits 0; with the guard removed, that same tree exits 101 on
# `package ID specification `tairitsu-website` did not match any packages`;
# a `cargo metadata` that itself fails (an unclosed table in Cargo.toml)
# exits 101 with no SKIP line.
bootstrap-order-example-test:
    @members="$(cargo metadata --no-deps --format-version 1)" || exit $?; \
    if printf '%s' "$members" | grep -q '"name":"tairitsu-website"'; then \
        cargo test --package tairitsu-website --test bootstrap_order; \
    else \
        echo "SKIP bootstrap-order-example-test: tairitsu-website is not a workspace member (examples/website stripped before just test, as .github/workflows/test.yml does); the pin runs from a full checkout, e.g. just ci"; \
    fi

# The browser-glue suite is the only function-level comparator between the WIT
# world and the host implementation, and it needs no node_modules (node's
# --experimental-strip-types resolves the TS sources through the repo hook).
browser-glue-test:
    cd packages/browser-glue && node --experimental-strip-types --test "test/**/*.test.ts"

# The npm mirror glue is a second copy of those readers (#251), so
# `browser-glue-test` never sees it: its guard matrix and its WIT arity pin
# (`MUT:mirror-remove-listener-arity` — jco binds positionally, so the check is
# `Function.length` in the suite, not something tsc can see) live in this package
# only. The suite runs with no node_modules; the typecheck is the one gate that
# reads the two sources without `@ts-nocheck` (`glue-node-list.ts`,
# `handle-segments.ts`), and it uses the browser-glue workspace's tsc when
# `just init` has run, else npx the way `build-glue-runtime` fetches esbuild.
npm-glue-test:
    cd packages/npm/celestia-tairitsu-web-glue && node --experimental-strip-types --test "test/**/*.test.ts"
    cd packages/npm/celestia-tairitsu-web-glue && if [ -x ../../browser-glue/node_modules/.bin/tsc ]; then ../../browser-glue/node_modules/.bin/tsc --noEmit -p tsconfig.json; else npx --yes -p typescript@6.0.3 tsc --noEmit -p tsconfig.json; fi

# Stage 3: the library-facing host client (load a component, call it
# synchronously). Its contract — fail-closed load, W6 capability enforcement, the
# W4 lifecycle — is plain JS, so it is tested without a browser.
host-client-test:
    cd packages/npm/tairitsu-host-client && node --experimental-strip-types --test "test/**/*.test.ts"

# W3 fail-closed boot: the loader (no swallowed instantiation errors) and the
# boot lifecycle (explicit entry, ready only after it ran) are plain JS, so
# their contract is tested without a browser.  Browser-level coverage of the
# same contract = `just browser-e2e` (needs shirabe + a Chromium binary).
packager-js-test:
    node --experimental-strip-types --test "packages/packager/test/*.test.ts"
    {{python}} scripts/browser_e2e.py --self-check

# Browser lane of the same contract (W3): loads a real page built from
# index.html.template with the real wrapper loader + boot runtime and asserts
# the lifecycle (instantiate -> entry -> ready) plus three fail-closed controls
# (corrupted bytes / no boot entry / missing import).  Needs `shirabe` on PATH
# (npm i -g @celestia-island/shirabe) and a Chromium binary; that is why this
# is NOT part of `just ci` — `packager-js-test` covers the browser-free half.
browser-e2e: glue-esm
    {{python}} scripts/browser_e2e.py --scenario component
    {{python}} scripts/browser_e2e.py --scenario csp
    {{python}} scripts/browser_e2e.py --scenario glue-imports
    {{python}} scripts/browser_e2e.py --scenario capability-exact
    {{python}} scripts/browser_e2e.py --scenario capability-undeclared
    {{python}} scripts/browser_e2e.py --scenario capability-overreach
    {{python}} scripts/browser_e2e.py --scenario capability-wasi
    {{python}} scripts/browser_e2e.py --scenario custom-root
    {{python}} scripts/browser_e2e.py --scenario mount-conflict-shell
    {{python}} scripts/browser_e2e.py --scenario mount-conflict-page
    {{python}} scripts/browser_e2e.py --scenario mount-missing
    {{python}} scripts/browser_e2e.py --scenario worker-boot
    {{python}} scripts/browser_e2e.py --scenario worker-terminate
    {{python}} scripts/browser_e2e.py --scenario worker-refused
    {{python}} scripts/browser_e2e.py --scenario worker-kill
    {{python}} scripts/browser_e2e.py --scenario two-instances
    {{python}} scripts/browser_e2e.py --scenario bad-bytes
    {{python}} scripts/browser_e2e.py --scenario missing-entry
    {{python}} scripts/browser_e2e.py --scenario missing-import

# The one lane with NO JavaScript stub: it builds `examples/e2e-real-component`
# (a real tairitsu-web guest, wasm32-wasip2) through the packager CLI and loads
# the packager's own dist, asserting the first render, one update round-trip
# (click -> signal -> patch -> DOM) and a clean console. It needs the whole
# build toolchain — cargo + the wasm32-wasip2 target, jco, the emitted glue
# modules, the pinned WASI preview2-shim — so it stays out of `just browser-e2e`.
#
# It builds the CLI itself when none is found, with `--no-default-features
# --features cli`: the default set pulls dev-server -> ssr -> tairitsu-ssr, which
# does not compile against the wasmtime 48 line, and this lane only needs the
# `build --target component` path. Reuse one with TAIRITSU_PACKAGER_BIN=<bin>.
browser-e2e-real: glue-esm
    {{python}} scripts/browser_e2e.py --scenario real-component

# Gate: every host interface tairitsu-web references is either wired in
# browser-glue or carries an explicit, justified allowance.
wit-surface-check:
    {{python}} scripts/check_wit_surface.py --check

# Gate: op-level companion to wit-surface-check. An interface can be wired while
# one of its declared ops has no host export — that is how `window.match-media`
# went missing with every interface-level count green, and how reduced-motion
# users silently lost their preference. Every declared op of a wired interface
# must be exported by the runtime table or carry a reason in
# packages/browser-glue/wit-op-allow.tsv.
#
# It also checks the OTHER direction: the runtime calls into the guest through
# `__wasmExports["<ns>/<iface>@<ver>"]?.<prop>`, and a property jco never emits
# evaluates to `undefined` — the notification is dropped with no error. That is
# how a guest's MutationObserver callback never ran (the bridge read
# `on_mutation` for a WIT func named `on-mutate`). At the start of this change
# sixteen wrong property names sat across 42 dispatch sites (the extra one is the
# window-resize bridge: `resize-callbacks`/`on_resize` ->
# `window-resize-callbacks`/`on-window-resize`);
# the reasons for the one deliberately left alone live in
# packages/browser-glue/wit-callback-allow.tsv.
wit-ops-check:
    {{python}} scripts/check_wit_ops.py --check

# Gate: arity. An interface can be wired, its ops can all exist, and an adapter can still
# take the wrong NUMBER of parameters — jco passes every declared argument positionally,
# so an extra one binds the guest's arguments to the wrong names and leaves the adapter's
# own last parameter undefined. That is how `event-target.remove-event-listener` (declared
# 2, written 3) returned `ok` while detaching nothing.
#
# The implementation side is MEASURED, never parsed: the gate imports the runtime modules
# (and, with --mirror, the npm mirror's glue modules) under node --experimental-strip-types
# and reads Function.length off the real INTERFACES tables. Only the WIT is parsed, and it
# is small. Parameters that differ are recorded, one direction per line, in
# packages/browser-glue/wit-arity-allow.tsv (the mirror keeps its own list beside its src/).
wit-arity-check:
    {{python}} scripts/check_wit_arity.py --check --mirror
    {{python}} scripts/check_wit_arity_inventory.py --check

# Gate: the composed tree must PARSE. The five gates above read the WIT as text —
# regexes over declared lines, Function.length over the runtime — and none of
# them knows a keyword from a name. PR #268 shipped a parameter named `type` and
# another named `func`, and every text gate was green; the guest crate's
# wit-bindgen build step refused it, three gates too late. This hands the tree to
# the same parser the build step uses.
wit-parse-check:
    {{python}} scripts/check_wit_parses.py --check

# Step 1: Fetch W3C/WHATWG WebIDL spec files into target/tairitsu-wit/webidl-cache/
wit-fetch-idl:
    @echo "Fetching WebIDL specs from w3c/webref..."
    {{python}} scripts/fetch_webidl.py

# Step 2: Parse cached WebIDL and generate WIT files under packages/browser-worlds/wit/generated/
wit-gen-wit:
    @echo "Generating WIT from cached WebIDL..."
    {{python}} scripts/generate_browser_wit.py

# Re-download all WebIDL specs (force even if cached)
wit-fetch-force:
    @echo "Force re-fetching all WebIDL specs..."
    {{python}} scripts/fetch_webidl.py --force

# Show WIT generation coverage statistics
wit-stats:
    {{python}} scripts/generate_browser_wit.py --stats

# ------
# TypeScript Glue generation (WIT → TypeScript)
# ------

# Generate TypeScript glue code from WIT files
# Reads:  packages/browser-worlds/wit/generated/*.wit
# Writes: packages/npm/celestia-tairitsu-web-glue/src/generated/*-glue.ts
glue-gen:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "TypeScript Glue generation (WIT → TypeScript)"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    {{python}} scripts/generate_browser_glue.py

# Show TypeScript glue generation coverage statistics
glue-stats:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "TypeScript Glue Statistics"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    {{python}} scripts/generate_browser_glue.py --stats

# Dry-run: show what glue generation would do without writing
glue-dry-run:
    {{python}} scripts/generate_browser_glue.py --dry-run

# Full pipeline: WIT + TypeScript Glue generation
wit-full: wit-gen glue-gen
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "✅ Full WIT → TypeScript Glue pipeline complete!"
    @echo "   Generated WIT: packages/browser-worlds/wit/generated/"
    @echo "   Generated Glue: packages/npm/celestia-tairitsu-web-glue/src/generated/"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"

# Show all W3C data sources used by the pipeline
wit-sources:
    {{python}} scripts/gen_wit_from_webidl.py --list-sources

# List all target WebIDL specs and their cache status
wit-list-specs:
    {{python}} scripts/fetch_webidl.py --list-specs

# Dry-run: show what the pipeline would do without downloading/writing
wit-dry-run:
    {{python}} scripts/gen_wit_from_webidl.py --dry-run

# ------
# Browser testing tasks
# ------

# Browser testing moved to shirabe (2026-10-17 browser-backbone
# consolidation): shirabe is the headless-browser backbone — it resolves
# and downloads Chromium on demand and serves the debug HTTP API. This
# repo drives it from a Python script (scripts/browser_e2e.py); these
# recipes stay as pointers for muscle memory.
browser-install:
    @echo "Chromium is resolved/downloaded by shirabe on demand."
    @echo "Install shirabe (npm i -g @celestia-island/shirabe) or use npx."

browser-list:
    @echo "Browser cache is owned by shirabe; run: shirabe --help"

browser-clear:
    @echo "Browser cache is owned by shirabe; remove its cache dir as needed."

# Run the browser-glue e2e suite through shirabe
test-browser:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Running browser-glue e2e tests via shirabe..."
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    python3 scripts/browser_e2e.py

test-browser-ci: test-browser
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "✅ Browser tests completed!"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"

# ------
# Documentation tasks
# ------

# Build documentation
doc:
    @echo "Building documentation..."
    cargo doc --no-deps --all-features

# Open documentation in browser
doc-open: doc
    @echo "Opening documentation in browser..."
    cargo doc --no-deps --all-features --open

# ------
# NPM publishing
# ------

# Generate and build all per-domain npm glue packages
npm-build-glue:
    @echo "Generating unified browser-glue package..."
    {{python}} scripts/build_npm_glue_packages.py

# Build Rust crates into optimized wasm component npm packages
npm-build-wasm crate="":
    @echo "Building WASM component packages..."
    {{python}} scripts/build_wasm_packages.py {{crate}}

# List compilable WASM crates
npm-list-wasm:
    {{python}} scripts/build_wasm_packages.py --list

# Build all npm packages (glue + runtime + wasm)
npm-build-all: npm-build-glue
    cd packages/npm/celestia-tairitsu-web-glue; npm run build
    {{python}} scripts/build_wasm_packages.py

# Publish all npm packages to @celestia scope (requires NPM_TOKEN env var)
publish: (publish-pkg "packages/npm/celestia-tairitsu-web-glue")
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "All npm packages published!"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"

# Publish a single npm package (dry-run by default)
publish-pkg dir:
    @echo "Publishing {{dir}}..."
    npm publish --access public --dry-run {{dir}}

# Publish for real (not dry-run) — requires NPM_TOKEN
publish-live:
    @{{python}} scripts/publish_live.py

# Build all npm packages locally
[script('python')]
npm-build:
    import subprocess, sys

    def npm_build(*fallback_dir):
        # Try workspace build first, fall back to a per-directory build.
        ws = subprocess.run(["npm", "run", "build", "-w", fallback_dir[0]])
        if ws.returncode != 0:
            d = fallback_dir[1]
            fb = subprocess.run(["npm", "run", "build"], cwd=d)
            sys.exit(fb.returncode)

    npm_build("@celestia/tairitsu-browser-glue", "packages/npm/celestia-tairitsu-web-glue")
    npm_build("@celestia/tairitsu-runtime", "packages/npm/celestia-tairitsu-runtime")

# Build CDN demo with esm.sh CDN URLs (for production deployment)
cdn-demo-prod:
    @echo "Building CDN demo (esm.sh mode)..."
    {{python}} scripts/build_cdn_demo.py --dist target/tairitsu-dist --cdn-mode esm-sh

# ------
# Utilities
# ------

# Update all dependencies
update:
    @echo "Updating dependencies..."
    cargo update

# Show project information
info:
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @echo "Tairitsu Build System"
    @echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
    @rustc --version
    @cargo --version
    @just --version
    @echo ""
    @echo "Available examples:"
    @echo "  - website:           New website demo (run with 'just dev')"
    @echo "  - wit-native-simple: trait-based composable WIT interfaces"
    @echo "  - wit-native-macro: macro-generated WIT interfaces"
    @echo ""
    @echo "Quick start:"
    @echo "  just dev            - Start web demo with hot reload"
    @echo "  just build-web      - Build web demo for production"
    @echo ""
    @echo "WIT generation (W3C WebIDL → WIT):"
    @echo "  just wit-gen        - Full pipeline: fetch + generate"
    @echo "  just wit-fetch-idl  - Only download WebIDL spec files"
    @echo "  just wit-gen-wit    - Only generate WIT from cache"
    @echo "  just wit-stats      - Show interface coverage statistics"
    @echo "  just wit-sources    - Show data source information"
    @echo ""
    @echo "Package structure:"
    @echo "  - packages/runtime:               Tairitsu core runtime"
    @echo "  - packages/macros:                Procedural macros"
    @echo "  - packages/browser-wit-resolver:  WIT package resolution + cache"
    @echo "  - packages/browser-worlds:        WIT world definitions (0.1.x hand-written,"
    @echo "                                    0.2.x generated from W3C WebIDL)"
    @echo "  - packages/npm/celestia-tairitsu-web-glue:          TypeScript/SWC browser API glue"
    @echo ""
    @echo "Visual regression:"
    @echo "  just visual-capture - Capture screenshots via debug API"
    @echo "  just visual-diff    - Compare screenshots against baseline"
    @echo "  just visual-update  - Update baseline from actual screenshots"

# ------
# Visual Regression Testing (Phase 3: pixel comparison + HTML report)
# ------

# Capture screenshots via debug API server (requires running dev --debug)
visual-capture:
    @{{python}} scripts/visual_capture.py

# Run visual diff comparison against baseline
visual-diff tolerance="0.01":
    cargo run --package tairitsu-packager --features visual-diff -- visual-diff --tolerance {{tolerance}}

# Update baseline images from actual screenshots
visual-update:
    cargo run --package tairitsu-packager --features visual-diff -- visual-diff --update-baseline

# Full visual regression pipeline: capture + diff + report
visual-regression: visual-capture
    just visual-diff
