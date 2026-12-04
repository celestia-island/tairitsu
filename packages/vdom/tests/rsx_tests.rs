//! rsx! output tests: what the macro builds for elements, classes, text and
//! keys. The `key:` tests below pin the element-identity contract that
//! `diff_element` relies on (a key is the differ's identity, never an HTML
//! attribute). MUT: rsx-key-is-identity.

use tairitsu_macros::rsx;
use tairitsu_vdom::VNode;

#[test]
fn test_rsx_simple_element() {
    let node = rsx! {
        div {}
    };

    match node {
        VNode::Element(elem) => {
            assert_eq!(elem.tag, "div");
        }
        _ => panic!("Expected element node"),
    }
}

/// `key:` is the element's identity for the differ, not an HTML attribute:
/// it lands on `VElement::key` and never in `attributes`. Before this it was
/// MUT: rsx-key-is-identity (route `key:` back to `.apply_attr` and these go
/// red: the key lands in `attributes`, measured)
/// emitted as `key="..."` on the DOM node, so keyed diff never ran for rsx
/// output and two components rendering the same tag into one slot were
/// patched into each other.
#[test]
fn rsx_key_is_the_element_identity_not_an_attribute() {
    let node = rsx! {
        div { key: "region", class: "map" }
    };

    match node {
        VNode::Element(elem) => {
            assert_eq!(elem.key.as_deref(), Some("region"));
            assert!(
                !elem.attributes.contains_key("key"),
                "key must not be written to the DOM"
            );
            assert_eq!(elem.class.to_string(), "map");
        }
        _ => panic!("Expected element node"),
    }
}

#[test]
fn rsx_key_accepts_an_expression() {
    let id = 7;
    let node = rsx! {
        li { key: format!("item-{id}") }
    };
    match node {
        VNode::Element(elem) => assert_eq!(elem.key.as_deref(), Some("item-7")),
        _ => panic!("Expected element node"),
    }
}

/// `key: i` with a plain index is the common list shape (and what hikari's
/// InputWrapper writes). Before this it became `key="0"` on the DOM node and
/// the differ never saw it; it is now the element's identity.
/// MUT: rsx-key-accepts-index (same mutation as above: `key="0"` on the DOM).
#[test]
fn rsx_key_accepts_an_index() {
    let items = ["a", "b"];
    let list: Vec<VNode> = items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            rsx! {
                li { key: i, "{item}" }
            }
        })
        .collect();
    let keys: Vec<Option<String>> = list
        .iter()
        .map(|n| match n {
            VNode::Element(elem) => elem.key.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(keys, vec![Some("0".to_string()), Some("1".to_string())]);
    for n in &list {
        if let VNode::Element(elem) = n {
            assert!(!elem.attributes.contains_key("key"));
        }
    }
}

#[test]
fn test_rsx_element_with_class() {
    let node = rsx! {
        div {
            class: "container"
        }
    };

    match node {
        VNode::Element(elem) => {
            assert_eq!(elem.tag, "div");
            assert_eq!(elem.class.to_string(), "container");
        }
        _ => panic!("Expected element node"),
    }
}

#[test]
fn test_rsx_element_with_child() {
    let node = rsx! {
        div {
            "Hello"
        }
    };

    match node {
        VNode::Element(elem) => {
            assert_eq!(elem.tag, "div");
            assert_eq!(elem.children.len(), 1);
        }
        _ => panic!("Expected element node"),
    }
}

#[test]
fn test_rsx_nested_elements() {
    let node = rsx! {
        div {
            span {}
        }
    };

    match node {
        VNode::Element(elem) => {
            assert_eq!(elem.tag, "div");
            assert_eq!(elem.children.len(), 1);
        }
        _ => panic!("Expected parent element"),
    }
}

#[test]
fn test_rsx_with_style() {
    let node = rsx! {
        div {
            style: "color: red"
        }
    };

    match node {
        VNode::Element(elem) => {
            assert!(!elem.style.static_styles.is_empty());
        }
        _ => panic!("Expected styled element"),
    }
}

/// An `if` without an `else` renders nothing when it is false: no extra empty
/// text node, so the siblings keep their indices (Dioxus's rsx does the same).
/// MUT:rsx-if-no-else-empty — with the arm back on `VNode::empty()` this test
/// reds with `left: 3`, `right: 2`.
#[test]
fn test_rsx_if_without_else_renders_nothing_when_false() {
    let show = false;
    let node = rsx! {
        div {
            "before"
            if show {
                span { class: "optional" }
            }
            "after"
        }
    };

    match &node {
        VNode::Element(elem) => {
            assert_eq!(elem.children.len(), 2);
        }
        _ => panic!("Expected element node"),
    }
    assert_eq!(node.render_to_html(), "<div>beforeafter</div>");
}

/// The `true` branch keeps rendering its children, in order.
/// MUT:rsx-if-no-else-empty — this test stays green under that mutation: it
/// pins the branch the change does not touch.
#[test]
fn test_rsx_if_without_else_renders_its_branch_when_true() {
    let show = true;
    let node = rsx! {
        div {
            "before"
            if show {
                span { class: "optional" }
                span { class: "second" }
            }
            "after"
        }
    };

    match &node {
        VNode::Element(elem) => {
            assert_eq!(elem.children.len(), 4);
        }
        _ => panic!("Expected element node"),
    }
    assert_eq!(
        node.render_to_html(),
        r#"<div>before<span class="optional"></span><span class="second"></span>after</div>"#
    );
}

/// A lone `if` without an `else` at the root is an empty fragment when it is
/// false: it renders zero nodes, never an empty text node.
/// MUT:rsx-if-no-else-empty — with the arm back on `VNode::empty()` this test
/// reds at the `matches!`.
#[test]
fn test_rsx_root_if_without_else_is_an_empty_fragment_when_false() {
    let node = rsx! {
        if false {
            div { "never" }
        }
    };

    assert!(matches!(node, VNode::Fragment(ref children) if children.is_empty()));
    assert_eq!(node.render_to_html(), "");
}
