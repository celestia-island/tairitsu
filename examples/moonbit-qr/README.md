# MoonBit port of the hikari QR component contract

`wit/qr.wit` is a copy of `hikari/packages/wasm/qr/wit/qr.wit`. The Rust
implementation lives in hikari and remains the production one; this port proves
the same contract can be implemented in MoonBit and that the resulting component
agrees with it on the recorded cases.

**It is not interchangeable for empty input.** `encode("")` returns a normal v1
symbol from the Rust component and `Err("qr encode: input is empty")` from this
one, because `allenli178/moon-qrcode` refuses an empty payload (`encode` and
`encode_segments([])` both raise `EmptyInput`). The contract says nothing about
emptiness, so a consumer that switches components observes a behaviour change on
an input the contract permits. Nothing in `expected/` covers it, and no fix is
offered here: the library cannot express it. Treat the two as equivalent for
non-empty payloads only.

## What is checked

`verify.py` compares the built component against matrices recorded from hikari's
Rust component (`expected/*.txt`, producer recorded in each file's header). The
recorded cases cover three symbol sizes and three ECC levels:

| case | input | symbol |
|---|---|---|
| `hello-world-m` | `HELLO WORLD` | 21×21, v1, M |
| `celestia-m` | `celestia` | 21×21, v1, M |
| `url-m` | `https://example.com/path?q=1` | 29×29, v3, M |
| `hello-world-q` | `HELLO WORLD` | 21×21, v1, Q |
| `hello-world-h` | `HELLO WORLD` | 25×25, v2, H |

All five match **module for module**.

### One known difference: ECC level L

At `ecc = l` the two implementations pick different masks (this port picks the
mask by ISO Annex J scoring; the Rust `qrcode` crate reaches a different
minimum), so the matrices differ while both decode to the same payload.

**How that was checked, and what this repository does *not* reproduce.** It was
done once by hand during development: encode `HELLO WORLD` at `ecc = l` with
both components, then decode each matrix with `zxing-cpp`'s Python bindings
(`zxingcpp.read_barcodes`), which returned `HELLO WORLD` / level `L` from both.
There is no script, fixture or CI step for it — reproducing it needs a QR decoder
this repository does not depend on, so the check is recorded here as a manual
observation rather than asserted by `verify.py`. Treat it as unverified by the
tree.

That difference is legal either way: the contract deliberately carries no mask
field, so the modules are the entire public surface and either choice satisfies
it. `L` is therefore not in `expected/` — adding it would encode one
implementation's mask choice as if it were part of the contract.

## Building

The pipeline lives at `scripts/moonbit_component.py` and needs the MoonBit
toolchain, `wit-bindgen` and `wasm-tools`:

```bash
python3 scripts/moonbit_component.py build \
    --wit examples/moonbit-qr/wit/qr.wit --world qr \
    --out examples/moonbit-qr \
    --impl examples/moonbit-qr/impl \
    --dep allenli178/moon-qrcode@0.2.0
```

Stages: generate → probe → escape → overlay → check → build → component. The
`--impl` directory mirrors the generated tree, so the hand-written implementation
lands next to the stub it replaces; `check` is the gate that decides whether it
actually satisfies the generated interface.

## Verifying

```bash
jco transpile examples/moonbit-qr/qr.component.wasm -o /tmp/qr-js
python3 examples/moonbit-qr/verify.py --js /tmp/qr-js/qr.component.js
```

## Implementation

`impl/gen/world/qr/encode.mbt` maps the WIT contract onto
[`allenli178/moon-qrcode`](https://mooncakes.io/modules/allenli178/moon-qrcode),
a pure-MoonBit ISO/IEC 18004 Model 2 encoder (versions 1–40, ECC L/M/Q/H,
Reed–Solomon over GF(2⁸), Annex J masking). The contract's defaults are applied
before the call:

- absent or `0` version ⇒ automatic selection (smallest symbol that fits);
- an explicit version pins the symbol, so a payload that does not fit is an
  error rather than a silently larger symbol — the same rule the Rust
  implementation follows;
- absent ECC ⇒ `m`.

## Why the dependency is not in a manifest

`wit-bindgen` rewrites `moon.mod` from scratch on every generation, so a
dependency added by hand survives until the next run and then disappears. It is
passed on the command line (`--dep`) instead, and the pipeline wires it into the
`moon.pkg` of every package that an overlaid `.mbt` landed in.
