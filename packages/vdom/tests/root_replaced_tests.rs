//! The mount root can be replaced out from under the runtime.
//!
//! A component whose root element is replaced by the differ (a route change
//! from an untagged loading element to a stamped component root, or a tag
//! change) leaves the embedder holding the OLD element for every later
//! `apply_patches`. The runtime therefore hands the embedder a hook: the
//! applier calls `on_root_replaced` with the new handle, and the embedder moves
//! its root reference. These tests pin the hook's contract; the diff shape
//! that triggers it (an untagged root vs a stamped one) is pinned in
//! component_identity_tests.
//!
//! MUT: root-replaced-hook (make on_root_replaced drop the callback and
//! `hook_is_called_with_the_new_handle` plus `registering_again_replaces_the_hook`
//! go red; make the ReplaceNode arm skip the was_root check and the downstream
//! player-actions welcome case goes red 3/3, measured on the branch before the
//! fix).

use std::cell::RefCell;
use std::rc::Rc;

#[test]
fn hook_is_called_with_the_new_handle() {
    let seen: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    tairitsu_vdom::runtime::set_root_replaced_callback(move |h| sink.borrow_mut().push(h));
    tairitsu_vdom::runtime::on_root_replaced(42);
    tairitsu_vdom::runtime::on_root_replaced(7);
    assert_eq!(*seen.borrow(), vec![42, 7]);
}

#[test]
fn registering_again_replaces_the_hook() {
    let a: Rc<RefCell<u32>> = Rc::new(RefCell::new(0));
    let b: Rc<RefCell<u32>> = Rc::new(RefCell::new(0));
    let sa = Rc::clone(&a);
    tairitsu_vdom::runtime::set_root_replaced_callback(move |_| *sa.borrow_mut() += 1);
    let sb = Rc::clone(&b);
    tairitsu_vdom::runtime::set_root_replaced_callback(move |_| *sb.borrow_mut() += 1);
    tairitsu_vdom::runtime::on_root_replaced(1);
    assert_eq!(*a.borrow(), 0, "the first hook must no longer fire");
    assert_eq!(*b.borrow(), 1);
}

#[test]
fn a_panic_in_the_hook_does_not_poison_the_registry() {
    tairitsu_vdom::runtime::set_root_replaced_callback(|_| panic!("hook boom"));
    let r = std::panic::catch_unwind(|| tairitsu_vdom::runtime::on_root_replaced(1));
    assert!(r.is_err());
    // The borrow was released on unwind: a new hook can still be registered.
    let hit: Rc<RefCell<u32>> = Rc::new(RefCell::new(0));
    let s = Rc::clone(&hit);
    tairitsu_vdom::runtime::set_root_replaced_callback(move |_| *s.borrow_mut() += 1);
    tairitsu_vdom::runtime::on_root_replaced(2);
    assert_eq!(*hit.borrow(), 1);
}

#[test]
fn diff_replaces_an_untagged_root_with_a_stamped_component_root() {
    // This is the exact shape that made the hook necessary: the first render
    // stored an untagged loading element, the route then produced a component
    // root carrying its component_type, and identity said "different node".
    use tairitsu_macros::{component, rsx};
    use tairitsu_vdom::{diff::diff, Patch, VNode};

    #[component]
    fn Loading() -> VNode {
        rsx! { div { class: "loading-container", "loading" } }
    }
    #[component]
    fn Page() -> VNode {
        rsx! { div { class: "app-layout", "page" } }
    }

    // The stored root predates the stamp (hand-built, so no component_type).
    let stored = rsx! { div { class: "loading-container", "loading" } };
    let next = Page(PageProps::default());
    let patches = diff(Some(&stored), &next);
    assert!(
        matches!(patches.as_slice(), [Patch::ReplaceNode { .. }]),
        "a root identity change must be one ReplaceNode: {patches:?}"
    );

    // Same component re-rendered: the root is kept and only its content moves.
    let again = Page(PageProps::default());
    let patches = diff(Some(&next), &again);
    assert!(!patches
        .iter()
        .any(|p| matches!(p, Patch::ReplaceNode { .. })));

    // And the tagged root is a different node from the untagged loading root
    // whichever way round the diff goes.
    let back = diff(Some(&next), &stored);
    assert!(matches!(back.as_slice(), [Patch::ReplaceNode { .. }]));
    let _ = Loading(LoadingProps::default());
}
