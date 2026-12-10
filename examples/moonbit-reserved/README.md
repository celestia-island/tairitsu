# Reserved-word probe

Two WIT worlds whose identifiers are spellings the MoonBit compiler refuses.

| file | shape | why |
|---|---|---|
| `wit/probe.wit` | `interface` members (`extend`, `declare`, `init`) with two of them as **parameter** names | exercises escaping in interface-generated code |
| `wit/world-export.wit` | a **world-level** export named `extend` | the shape the pipeline exists for |

Both matter, and the second is the one that caught the design's actual hole.

`wit-bindgen moonbit` emits WIT names verbatim. It escapes a few itself
(measured: `init` → `init_`, `main` → `main_`, `enumview` → `enumview_`) but not
`extend`, so the pipeline's own escape stage is still needed.

The first version of the extractor only looked at `interface` members, so a
world-level export was invisible to it: the pipeline reported `reserved 0`, then
failed at `moon check` with `Parse error, unexpected token 'extend'` — a message
that never mentions reserved words. `wit/world-export.wit` is the regression
guard for that.

Both are import/export only with no hand-written implementation needed beyond the
one stub below, so the whole thing stays a build-time check.

```bash
python3 scripts/moonbit_component.py build \
    --wit examples/moonbit-reserved/wit/probe.wit --world probe \
    --out target/moonbit-reserved --clean
```

For the world-export fixture the world declares an export, so a one-line
implementation is required; `impl/` carries it and is overlaid the same way the
QR example's implementation is.
