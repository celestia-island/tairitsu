// Pins the facade re-exports of the two styling macros: without the
// `pub use tairitsu_macros::{include_scss, scss}` lines in lib.rs this
// file does not compile (rv-tair-r2 S2-2: an otherwise-unused re-export
// never gets exercised, so this usage is the compile-face proof that
// catches the silent removal).

// MUT: facade-reexport-removal -- deleting the include_scss/scss re-export
// from lib.rs must red every assertion in this file (rv-tair-r2 S2-2/M5).

use tairitsu::include_scss;

include_scss!("tests/fixtures/facade.scss");

// The generation macro rides the same hand-written `pub use` list (rv210c
// S2: without a usage here, deleting its re-export stayed green in-crate).
// It also pins the facade VALUE: a consumer that only depends on `tairitsu`
// reads the floor through this path, not through `tairitsu_macros` directly.
//
// MUT: facade-generation-removal -- deleting `dep_tracking_generation` from
// the re-export list, or lowering the expanded literal below 2, reds here.
const FACADE_GENERATION: u32 = tairitsu::dep_tracking_generation!();
const _: () = assert!(FACADE_GENERATION >= 2);

// `class_names` had zero callers in the whole workspace (rvdoca): it is a
// public method the generated rustdoc advertises, so its exact output --
// space-joined, in the order given -- is pinned here.
//
// MUT: class_names-contract -- changing the separator or dropping a class
// reds this.
#[test]
fn facade_class_names_joins_in_the_given_order() {
    assert_eq!(
        FacadeClasses::class_names(&[FacadeClasses::FacadeChipOn, FacadeClasses::FacadeBtn]),
        "facade-chip--on facade-btn",
    );
    assert_eq!(FacadeClasses::class_names(&[]), "");
    assert_eq!(
        FacadeClasses::class_names(FacadeClasses::ALL),
        "facade-btn facade-chip--on",
    );
}

#[test]
fn facade_enum_carries_the_sheet_classes() {
    assert_eq!(FacadeClasses::FacadeBtn.as_str(), "facade-btn");
    assert_eq!(FacadeClasses::FacadeChipOn.as_str(), "facade-chip--on");
    assert_eq!(FacadeClasses::COUNT, 2);
}
