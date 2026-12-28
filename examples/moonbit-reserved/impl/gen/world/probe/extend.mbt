///|
/// `wit/world-export.wit` declares `export extend: func(x: u32) -> u32`. The
/// escape stage renames the generated declaration to `extend_`, so the
/// implementation has to use the escaped name too — this file is proof that the
/// rename reaches the generation boundary and not just the probe.
pub fn extend_(x : UInt) -> UInt { x }
