# Reserved-word probe

A WIT world whose identifiers are all spellings the MoonBit compiler refuses:
`extend`, `continue`, `declare`, `nobreak`, `init`, `main`.

`wit-bindgen moonbit` emits those names verbatim, so without the escape stage the
generated package does not compile. This fixture is the end-to-end exercise of
that stage — the QR example has none of these words, so on its own it would
leave the pipeline's headline behaviour untested.

It is import-only, so no hand-written implementation is needed: the pipeline can
run generate → probe → escape → check → build → component with no overlay.

```bash
python3 scripts/moonbit_component.py build \
    --wit examples/moonbit-reserved/wit/probe.wit --world probe \
    --out /tmp/moonbit-reserved
```

Expected: the probe reports six reserved words, the escape stage reports one
rewritten file, and the remaining stages succeed.

Two of the six (`nobreak`, `main`) are **parameter** names rather than function
names. That is deliberate: rewriting only `name(` leaves the signature
unescaped, and the build fails at `moon check` with a type error that does not
mention reserved words at all.
