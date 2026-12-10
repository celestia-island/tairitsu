// Pins the facade re-exports of the two styling macros: without the
// `pub use tairitsu_macros::{include_scss, scss}` lines in lib.rs this
// file does not compile (rv-tair-r2 S2-2: an otherwise-unused re-export
// never gets exercised, so this usage is the compile-face proof that
// catches the silent removal).

// MUT: facade-reexport-removal -- deleting the include_scss/scss re-export
// from lib.rs must red every assertion in this file (rv-tair-r2 S2-2/M5).

use tairitsu::include_scss;

include_scss!("tests/fixtures/facade.scss");

#[test]
fn facade_enum_carries_the_sheet_classes() {
    assert_eq!(FacadeClasses::FacadeBtn.as_str(), "facade-btn");
    assert_eq!(FacadeClasses::FacadeChipOn.as_str(), "facade-chip--on");
    assert_eq!(FacadeClasses::COUNT, 2);
}
