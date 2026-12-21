# Build, Test, and Release

## Daily commands

```bash
just build-dev
just test
just clippy
just fmt
```

## Required gates before merge

```bash
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
cd packages/browser-glue && npm run typecheck
cd ../.. && python3 scripts/browser_e2e.py
```

## Browser lanes

`scripts/browser_e2e.py` is the browser-level half of the W3 fail-closed boot contract: it drives
a real Chromium through shirabe's HTTP debug API and asserts what a JavaScript stub cannot. It
needs `shirabe` on `PATH` (`--shirabe-bin` / `SHIRABE_BIN` override it) plus a Chromium binary
shirabe can resolve, which is why the lane is not part of `just ci`; the browser-free half of the
same contract is `just packager-js-test`. `just browser-e2e` runs the stub scenarios, and
`just browser-e2e-real` runs the one lane with no stub at all — it builds a real `wasm32-wasip2`
guest through the packager and therefore needs the full toolchain (cargo, the `wasm32-wasip2`
target, jco, the emitted glue modules and the pinned WASI preview2-shim).

### Browser instances and upstream gaps

The workspace's browser-automation rule (rule 10.6) wants a lane to probe an already-running CDP
endpoint (`/json/version`) and reuse its page, and gives a browser it must start a fixed
persistent profile and a fixed port. As of shirabe 0.3.0 (npm `@celestia-island/shirabe`, crates.io `shirabe`) the persistent profile is available; CDP reuse is
still an upstream gap. Measured against 0.3.0 and its master branch:

| Capability | shirabe 0.3.0 | shirabe master |
|:--|:--|:--|
| Reuse an existing CDP endpoint | `shirabe debug` accepts only `--port`, `--url` and `--proxy`. `DebugServerConfig` has no endpoint field, and the engine always spawns its own Chromium with `--remote-debugging-port=<free port>`; `/json/version` is read only to send `Browser.close` when the browser is shut down. | unchanged |
| Persistent profile | Available since 0.3.0: `SHIRABE_PROFILE_DIR` is read and passed as `--user-data-dir`, so consecutive runs share a profile. A plain directory path is kept as-is, while `<root>:<workspace\|user>:<owner_id>` keeps two owners apart; a mistyped value is refused. | same |

Until CDP reuse lands, `scripts/browser_e2e.py` starts one dedicated `shirabe debug` per run
(`--port 0`, i.e. a free port) and tears it down with its process group: shirabe is a node shim
over a native binary, so killing only the shim would leave the browser and its lease slot behind.
It does not pin the debug port by default either — shirabe caps concurrent browsers
machine-wide through `SHIRABE_MAX_TABS` (default 3), and a pinned port that collides with a stale
or concurrent run would silently make this script drive that run's browser instead of its own.
The harness raises the cap to 8 for its own run rather than closing another run's tabs.

One scenario needs raw CDP beyond shirabe's debug API: `match-media` sends
`Emulation.setEmulatedMedia`. It finds the devtools port on the Chromium this run's shirabe
spawned (walking the shirabe process's children for `--remote-debugging-port`), attaches to the
page this run loaded, and closes the socket afterwards; another run's browser is never touched.
`worker-kill` prints SKIP and exits 0 by default: the control is only meaningful on a
multi-process browser (shirabe adds `--single-process` only when `SHIRABE_SINGLE_PROCESS`
is set, which these lanes do not set), because a spinning Worker blocks a single-process
browser itself and navigation never returns. `--force-worker-kill` runs it anyway.

When shirabe ships an endpoint, the attach path can be added to midori's probe: the
consumer probe `tools/web_probe.py` in the midori repository takes `--cdp-port` (default 9222,
`0` disables), reads that endpoint's `/json/version`, prints what it found and says why it cannot
be attached yet; that is where the attach path would land once shirabe accepts
an endpoint. The throwaway profile is gone wherever a consumer sets it: the midori probe passes
`SHIRABE_PROFILE_DIR` for its child, and 0.3.0 honours it (older releases ignore it). This
repo's own `scripts/browser_e2e.py` does not set it yet, so its browsers still use the
default throwaway profile. A dedicated per-run instance is still the only shape shirabe
allows for a page of its own — not a discretionary choice — because CDP reuse has not shipped.
`scripts/browser_e2e.py` itself has no `--cdp-port`: it never reuses a browser, and its instance
is torn down with the run.

## WIT generation pipeline

```bash
just gen-wit-fetch
just gen-wit
just gen-wit-all
```
