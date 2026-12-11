// MUT: all-list-mutation -- dropping a variant from ALL reds the count
// assertion below, and reversing ALL reds the order assertion (both named
// by the rv203 mutation campaigns).
//
// Pins the generated ALL / COUNT pair a consumer walks: ALL must list every
// variant exactly once and as_str() must agree with it, in sorted
// variant-name order (the generator's BTreeMap order — deterministic, not
// the sheet's declaration order; a sheet-ordered ALL never passes this
// fixture). The fixture is deliberately NOT in alphabetical order, so this
// assertion can tell the two apart.

// MUT: all-shape-and-count -- making ALL an inline array (`[Self; N]`) reds
// the &&'static [T] pin below with E0308; a COUNT that drifts from ALL.len()
// reds the equality assertion. Both measured (rv205a M5/M6, rv205b M3a/3b).

use tairitsu::include_scss;

include_scss!("tests/fixtures/all.scss");

#[test]
fn all_lists_every_variant_and_count_agrees() {
    assert_eq!(AllClasses::COUNT, AllClasses::ALL.len());
    // Type pin (rv203a m7 / rv205c S2-2): `let x: &'static [T] = T::ALL`
    // would accept an inline array through unsized coercion, so the shape
    // is pinned where coercion cannot reach: a const of the exact slice
    // type. `SHAPE_REF` only compiles when ALL really is a slice.
    // A plain `const SHAPE: &'static [T] = T::ALL` still unsizes an inline
    // array, so the reference-of-reference form is the one that bites:
    // `&&[T]` cannot be built from `&[T; N]` by coercion.
    const SHAPE: &'static [AllClasses] = AllClasses::ALL;
    const SHAPE_REF: &&'static [AllClasses] = &AllClasses::ALL;
    assert_eq!((*SHAPE_REF).len(), 3);
    fn takes_slice(s: &[AllClasses]) -> usize {
        s.len()
    }
    assert_eq!(takes_slice(SHAPE), 3);
    assert_eq!(AllClasses::COUNT, 3);
    // Sorted variant order (Aaa, Mmm, Zzz) — the sheet declares zzz first.
    let names: Vec<&'static str> = AllClasses::ALL.iter().map(|v| v.as_str()).collect();
    assert_eq!(names, vec!["facade-aaa", "facade-mmm", "facade-zzz"]);
}
