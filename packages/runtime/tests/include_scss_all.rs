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

use tairitsu::include_scss;

include_scss!("tests/fixtures/all.scss");

#[test]
fn all_lists_every_variant_and_count_agrees() {
    assert_eq!(AllClasses::COUNT, AllClasses::ALL.len());
    assert_eq!(AllClasses::COUNT, 3);
    // Sorted variant order (Aaa, Mmm, Zzz) — the sheet declares zzz first.
    let names: Vec<&'static str> = AllClasses::ALL.iter().map(|v| v.as_str()).collect();
    assert_eq!(names, vec!["facade-aaa", "facade-mmm", "facade-zzz"]);
}
