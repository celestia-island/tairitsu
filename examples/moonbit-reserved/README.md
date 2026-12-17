# Reserved-word probe

Why the pipeline has an escape stage at all, and what the stage can and cannot
do. Everything here is measured; the numbers are re-derivable with the commands
given.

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

So the escape stage exists for exactly four names today. It asks the compiler
rather than holding a list because that delta moves: widening `wit-bindgen`'s
table shrinks it, a new compiler keyword grows it, and a baked list would be
wrong in one direction on the next release with nothing to notice.

Re-derive it with:

```bash
python3 scripts/moonbit_kw_probe.py probe --names declare,extend,lexmatch,nobreak
# then emit each as a world export through wit-bindgen and compare the name
```

### Type names are not part of this

`wit-bindgen` PascalCases type names and upper-cases enum variants and flags:

```
record extend    -> struct Extend
enum enumview    -> enum Enumview { MAIN; INIT }
flags declare    -> struct Declare(Byte) + enum DeclareFlag { NOBREAK; LEXMATCH }
```

MoonBit's reserved words are lowercase, so those shapes cannot collide. Only
**function names, parameters, record fields and world items** — the snake_case
namespace — need escaping.

## The three fixtures

All three are built by `just moonbit-reserved-example`.

| file | shape | the bug it pins |
|---|---|---|
| `wit/probe.wit` | interface members named after the four gap words, two of them as **parameter** names | escaping that stops at function declarations. `wit-bindgen` writes `(nobreak : UInt)` in the signature and `(nobreak)` at the call site; renaming only `name(` left the signature alone and the package did not resolve |
| `wit/world-export.wit` | a **world-level** export named `extend` | an extractor that only reads `interface` members. Before the fix this reported `reserved 0` and the build died at `moon check` with `Parse error, unexpected token 'extend'` — a message that never mentions reserved words |
| `wit/record-field.wit` | an **inline** record whose fields are reserved words | (a) renaming a field's declaration but not its access — `wit-bindgen` writes both `extend : UInt` and `(o).extend`, so they have to move together; (b) an extractor that needed a line-leading `name: type`, which an inline record never has |

Each one fails again if its fix is reverted; that is how they were checked.

## What the stage rewrites, and what it protects

Rewritten, outside protected regions:

- `pub fn name(` and `declare pub fn name(` — declarations
- `name(` — call sites
- `name :` — parameters and record fields
- `(name)` — parenthesised references
- `.name` — record field access

Protected:

- double-quoted strings, which carry `#export_name` spellings — changing one
  would alter the component's contract
- `//` comments, including `///` docs — rewriting prose turns a correct comment
  into a lie (measured: `// coded as extend(x)` came back as `extend_(x)`)

Not protected, and safe anyway: `#|` inline WASM bodies. Their tokens are
`local.get`, `(local i32)`, `$moonbit.gc.malloc` — none match the five patterns
above. Verified by running the stage over a real generated `ffi.mbt` with all 47
reserved words: zero changes.

## Scope

The stage walks only the directories `wit-bindgen` writes (`gen/`, `interface/`,
`world/`). It used to walk the whole tree, which included `.mooncakes/` — 187
`.mbt` files of dependency source in the QR example's tree. Whenever the probe
found a reserved word it also renamed identifiers inside third-party packages,
persistently.

## Known limits

- The rewrite is textual and position-aware, not a parse. A shape outside the
  five above is missed; `moon check` is the gate that catches it. That is the
  design: the probe and the rewrite only have to be good enough for the compiler
  to give its verdict.
- **The four-name gap is an upstream bug.** `wit-bindgen` has an escape table and
  these four are not in it. Working around it locally is the current choice; the
  alternative is to report it upstream, which has not been done.
- The delta is checked against one compiler build. A different `moonc` may
  reserve more, which is why the cache is keyed on the full `moonc -v` string
  and a different build is a miss rather than a stale hit.
