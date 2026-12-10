# Reserved-word probe

Why the pipeline has an escape stage at all, measured rather than assumed.

## The measurement

`moonc v1.0.0-rc2+ca74ebe6d` refuses 47 identifiers. Cross-referencing that set
against what `wit-bindgen moonbit` 0.64.0 emits for a world-level export named
after each one:

| bucket | count | what it means |
|---|---|---|
| refused by the compiler | 47 | the probe's `--when generate` answer |
| cannot be written as a WIT name | 6 | `as` `async` `enum` `import` `type` `with` are WIT keywords — the contract cannot express them, so they never reach us |
| escaped by `wit-bindgen` itself | 37 | `init` → `init_`, `main` → `main_`, `continue` → `continue_`, … |
| **left alone by `wit-bindgen`** | **4** | `declare` `extend` `lexmatch` `nobreak` |

So the escape stage exists for exactly four names today. It is written to ask
the compiler rather than to hold a list, because those four will change: when
`wit-bindgen` widens its table the delta shrinks, and when the compiler adds a
keyword the delta grows. A baked list would be wrong in one direction on the
next release and nobody would notice.

To re-derive the table:

```bash
python3 scripts/moonbit_kw_probe.py probe --names declare,extend,lexmatch,nobreak
# then try each as a world export in wit-bindgen and compare the emitted name
```

## The two fixtures

Both worlds are checked by `just moonbit-reserved-example`.

| file | shape | guards against |
|---|---|---|
| `wit/probe.wit` | interface members named after the four gap words, two of them as **parameter** names | escaping that stops at function declarations — a `nobreak : UInt` parameter has to be renamed with its declaration or the package does not resolve |
| `wit/world-export.wit` | a **world-level** export named `extend` | an extractor that only reads `interface` members, which is what the first version did |
| `wit/record-field.wit` | an **inline** record whose fields are `extend`/`nobreak` | (a) renaming a field's declaration without its access — `wit-bindgen` writes both `extend : UInt` and `(o).extend`, and they have to move together; (b) an extractor that needs a line-leading `name: type`, which an inline record never has |

The world-export one is the sharper of the two. Before the fix the extractor
reported `reserved 0` for it, the escape stage rewrote nothing, and the build
died at `moon check` with

```
Parse error, unexpected token `extend`
```

— a message that never mentions reserved words. Reverting the extractor change
makes the fixture fail again at exactly that point, so it is a real guard and
not decoration.

## What is not covered

Escaping is textual and position-aware, not a parse. It rewrites:

- `pub fn name(` / `declare pub fn name(`
- `name(` at a call site
- `name :` as a parameter declaration
- `(name)` as a parenthesised reference

It protects double-quoted strings (they carry `#export_name` spellings) and
line comments. It does **not** parse, so a shape outside those four would be
missed — `moon check` is the gate that catches it, which is the whole design:
the probe and the rewrite only have to be good enough for the compiler to give
its verdict.
