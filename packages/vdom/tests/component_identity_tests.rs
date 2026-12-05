//! Component identity: a component's root carries the component's type, and
//! the differ treats two components rendering the same tag as different nodes.
//!
//! rsx inlines component calls, so before this the tree had no component
//! boundary: two components that both render a div into one slot were patched
//! into each other. The component macro now stamps its type on the root, and
//! the differ only when both the component type and the tag and the key match
//! treats two elements as the same node.
//!
//! MUT: component-type-identity (make same_element_identity ignore
//! component_type and `different_components_with_identical_markup_are_replaced`
//! plus `component_against_plain_element_is_replaced` go red: 5 pass / 2 fail,
//! measured; make the macro skip the stamp and every test that names a type
//! goes red).

use tairitsu_macros::{component, rsx};
use tairitsu_vdom::diff::diff;
use tairitsu_vdom::{Patch, VNode};

#[component]
fn WorldMap() -> VNode {
    rsx! { div { class: "map world", "world" } }
}

#[component]
fn RegionView() -> VNode {
    rsx! { div { class: "map region", "region" } }
}

#[component]
fn SameShapeA() -> VNode {
    // Identical tag, class and text to SameShapeB: only the type differs.
    rsx! { div { class: "x", "x" } }
}

#[component]
fn SameShapeB() -> VNode {
    rsx! { div { class: "x", "x" } }
}

#[component]
fn FragmentRoot() -> VNode {
    rsx! { p { "a" } p { "b" } }
}

#[component]
fn Counter(#[props(default = 0)] count: u32) -> VNode {
    rsx! { div { class: "c", "{count}" } }
}

#[component]
fn Inner(#[props(default)] text: String) -> VNode {
    rsx! { div { class: "inner", "{text}" } }
}

#[component]
fn Outer(#[props(default)] text: String) -> VNode {
    Inner(InnerProps { text })
}

fn root_type(node: &VNode) -> Option<&'static str> {
    match node {
        VNode::Element(e) => e.component_type,
        _ => None,
    }
}

#[test]
fn component_root_carries_the_component_type() {
    let a = WorldMap(WorldMapProps::default());
    let b = RegionView(RegionViewProps::default());
    let ta = root_type(&a).expect("WorldMap has an element root");
    let tb = root_type(&b).expect("RegionView has an element root");
    assert!(ta.ends_with("::WorldMap"), "{ta}");
    assert!(tb.ends_with("::RegionView"), "{tb}");
    assert_ne!(ta, tb);
}

/// Two components with a byte-identical root are still different nodes.
#[test]
fn different_components_with_identical_markup_are_replaced() {
    let old = SameShapeA(SameShapeAProps::default());
    let new = SameShapeB(SameShapeBProps::default());
    let patches = diff(Some(&old), &new);
    assert_eq!(patches.len(), 1, "one ReplaceNode");
    assert!(matches!(patches[0], Patch::ReplaceNode { .. }));
}

/// Re-rendering the same component keeps the node: text update, no replacement.
#[test]
fn same_component_is_updated_in_place() {
    let old = Counter(CounterProps { count: 1 });
    let new = Counter(CounterProps { count: 2 });
    let patches = diff(Some(&old), &new);
    assert!(
        !patches
            .iter()
            .any(|p| matches!(p, Patch::ReplaceNode { .. })),
        "same component must keep its node: {patches:?}"
    );
}

/// A hand-written element has no component type and keeps the tag-and-key rule.
#[test]
fn untagged_elements_keep_the_tag_and_key_rule() {
    let old = rsx! { div { key: "a", "x" } };
    let new = rsx! { div { key: "b", "x" } };
    let patches = diff(Some(&old), &new);
    assert!(matches!(patches[0], Patch::ReplaceNode { .. }));

    let old = rsx! { div { "x" } };
    let new = rsx! { div { "y" } };
    let patches = diff(Some(&old), &new);
    assert!(!patches
        .iter()
        .any(|p| matches!(p, Patch::ReplaceNode { .. })));
}

/// A component whose root is a fragment has no single root to stamp; its
/// children stay untagged and the fragment is returned unchanged.
#[test]
fn fragment_root_is_left_untagged() {
    let node = FragmentRoot(FragmentRootProps::default());
    match &node {
        VNode::Fragment(children) => {
            assert_eq!(children.len(), 2);
            assert!(children.iter().all(|c| root_type(c).is_none()));
        }
        other => panic!("expected a fragment, got {other:?}"),
    }
}

/// Nested components: the outer component stamps the node it returns, which is
/// the inner root. The outer type wins because that is what the caller swaps.
#[test]
fn outer_component_owns_the_root_stamp() {
    let node = Outer(OuterProps {
        text: "hi".to_string(),
    });
    assert!(root_type(&node).unwrap().ends_with("::Outer"));
}

/// The same component swapped against a hand-written element of the same tag
/// is also a replacement: a tagged node and an untagged one are different.
#[test]
fn component_against_plain_element_is_replaced() {
    let old = WorldMap(WorldMapProps::default());
    let new = rsx! { div { class: "map world", "world" } };
    let patches = diff(Some(&old), &new);
    assert!(
        matches!(patches[0], Patch::ReplaceNode { .. }),
        "{patches:?}"
    );
}
