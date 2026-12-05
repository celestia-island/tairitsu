use std::{cell::RefCell, collections::HashMap, fmt, rc::Rc};

use crate::{svg::SafeSvg, EventData};

/// Type-erased element ref that can be stored in VNode.
///
/// This wraps an `Rc<RefCell<Option<Box<dyn Any>>>>` to allow
/// storing refs of any platform-specific element type.
pub type AnyElementRef = Rc<RefCell<Option<Box<dyn std::any::Any>>>>;

/// Trait for attribute values that can be optionally rendered.
/// This allows `attr` to accept both `T` and `Option<T>` values.
pub trait IntoAttrValue {
    fn into_attr_value(self) -> Option<String>;
}

// Implement for common non-Option types
impl IntoAttrValue for &str {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for String {
    fn into_attr_value(self) -> Option<String> {
        Some(self)
    }
}

impl IntoAttrValue for i32 {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for i64 {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for u32 {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for u64 {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for usize {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for bool {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for f64 {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

impl IntoAttrValue for f32 {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

// Implement for Option types
impl<T: ToString> IntoAttrValue for Option<T> {
    fn into_attr_value(self) -> Option<String> {
        self.map(|v| v.to_string())
    }
}

// Blanket implementation for references to ToString types
impl<T: ToString + Clone> IntoAttrValue for &T {
    fn into_attr_value(self) -> Option<String> {
        Some(self.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum VNode {
    Element(Box<VElement>),
    Text(VText),
    Fragment(Vec<VNode>),
    DynamicText(DynamicText),
}

#[derive(Clone)]
pub struct DynamicText {
    pub initial: String,
    pub compute: Rc<RefCell<dyn FnMut() -> String>>,
    pub key: Option<String>,
}

impl DynamicText {
    pub fn new<F>(initial: String, compute: F) -> Self
    where
        F: FnMut() -> String + 'static,
    {
        Self {
            initial,
            compute: Rc::new(RefCell::new(compute)),
            key: None,
        }
    }

    /// Set an identity key for this dynamic text node.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
}

impl PartialEq for DynamicText {
    fn eq(&self, other: &Self) -> bool {
        self.initial == other.initial && self.key == other.key
    }
}

impl fmt::Debug for DynamicText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DynamicText")
            .field("initial", &self.initial)
            .finish()
    }
}

impl Default for VNode {
    fn default() -> Self {
        VNode::Fragment(Vec::new())
    }
}

/// Helper function to create an empty VNode
pub fn empty_vnode() -> VNode {
    VNode::default()
}

pub type EventHandler = Rc<RefCell<dyn FnMut(Box<dyn EventData>)>>;

pub type DynamicCompute = Rc<RefCell<dyn FnMut() -> String>>;

/// Push a child vnode into an element's child list, flattening fragments.
///
/// `Fragment` is a *transparent* grouping: the renderer (`render_vnode`),
/// the HTML serializer (`write_html`) and the diff all treat its members as
/// direct children of the surrounding element. Storing a fragment as one
/// entry in `VElement::children` therefore makes the vnode child indexes and
/// the DOM child indexes disagree, and every patch resolved by index lands on
/// the wrong node — most visibly, `for` loops over a growing list (which rsx
/// expands to a fragment child) insert rows at a fragment-local index and
/// the rendered list appears frozen.
///
/// Flattening here keeps `children` positionally identical to the DOM at
/// every level. Empty fragments contribute nothing, which also matches the
/// renderer (an empty fragment appends no nodes).
fn push_flattened(children: &mut Vec<VNode>, child: VNode) {
    match child {
        VNode::Fragment(members) => {
            for member in members {
                push_flattened(children, member);
            }
        }
        other => children.push(other),
    }
}

pub struct VElement {
    pub tag: String,
    pub key: Option<String>,
    /// Which component macro rendered this element; part of its identity for
    /// the differ (component_type AND tag AND key).
    pub component_type: Option<&'static str>,
    pub attributes: HashMap<String, String>,
    pub children: Vec<VNode>,
    pub style: Style,
    pub class: Classes,
    pub event_handlers: HashMap<String, EventHandler>,
    pub inner_html: Option<String>,
    pub element_ref: Option<AnyElementRef>,
    pub dynamic_attributes: Vec<(String, DynamicCompute)>,
    pub dynamic_styles: Vec<(String, DynamicCompute)>,
    pub dynamic_classes: Vec<DynamicCompute>,
}

impl PartialEq for VElement {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag
            && self.key == other.key
            && self.component_type == other.component_type
            && self.attributes == other.attributes
            && self.children == other.children
            && self.style == other.style
            && self.class == other.class
            && self.inner_html == other.inner_html
            && {
                let mut a: Vec<&str> = self.event_handlers.keys().map(|s| s.as_str()).collect();
                let mut b: Vec<&str> = other.event_handlers.keys().map(|s| s.as_str()).collect();
                a.sort();
                b.sort();
                a == b
            }
            && {
                let mut a: Vec<&str> = self
                    .dynamic_attributes
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect();
                let mut b: Vec<&str> = other
                    .dynamic_attributes
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect();
                a.sort();
                b.sort();
                a == b
            }
            && {
                let mut a: Vec<&str> = self
                    .dynamic_styles
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect();
                let mut b: Vec<&str> = other
                    .dynamic_styles
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect();
                a.sort();
                b.sort();
                a == b
            }
            && self.dynamic_classes.len() == other.dynamic_classes.len()
    }
}

impl fmt::Debug for VElement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VElement")
            .field("tag", &self.tag)
            .field("key", &self.key)
            .field("component_type", &self.component_type)
            .field("attributes", &self.attributes)
            .field("children", &self.children)
            .field("style", &self.style)
            .field("class", &self.class)
            .field(
                "event_handlers",
                &self.event_handlers.keys().collect::<Vec<_>>(),
            )
            .field(
                "dynamic_attributes",
                &self
                    .dynamic_attributes
                    .iter()
                    .map(|(k, _)| k)
                    .collect::<Vec<_>>(),
            )
            .field(
                "dynamic_styles",
                &self
                    .dynamic_styles
                    .iter()
                    .map(|(k, _)| k)
                    .collect::<Vec<_>>(),
            )
            .field("dynamic_classes", &self.dynamic_classes.len())
            .finish()
    }
}

impl Clone for VElement {
    fn clone(&self) -> Self {
        Self {
            tag: self.tag.clone(),
            key: self.key.clone(),
            component_type: self.component_type,
            attributes: self.attributes.clone(),
            children: self.children.clone(),
            style: self.style.clone(),
            class: self.class.clone(),
            event_handlers: self.event_handlers.clone(),
            inner_html: self.inner_html.clone(),
            element_ref: self.element_ref.clone(),
            dynamic_attributes: self.dynamic_attributes.clone(),
            dynamic_styles: self.dynamic_styles.clone(),
            dynamic_classes: self.dynamic_classes.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VText {
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    pub static_styles: String,
    pub css_variables: Vec<(String, String)>,
}

impl std::fmt::Display for Style {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.static_styles)?;
        for (i, (name, value)) in self.css_variables.iter().enumerate() {
            if i > 0 || !self.static_styles.is_empty() {
                write!(f, ";")?;
            }
            write!(f, "{}:{}", name, value)?;
        }
        Ok(())
    }
}

impl Style {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(mut self, name: &str, value: &str) -> Self {
        if !self.static_styles.is_empty() {
            self.static_styles.push(';');
        }
        self.static_styles.push_str(&format!("{}:{}", name, value));
        self
    }

    pub fn add_custom(mut self, name: &str, value: &str) -> Self {
        self.css_variables
            .push((name.to_string(), value.to_string()));
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Classes {
    pub static_classes: String,
}

impl std::fmt::Display for Classes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.static_classes)
    }
}

impl Classes {
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, class: &str) -> Self {
        if !self.static_classes.is_empty() {
            self.static_classes.push(' ');
        }
        self.static_classes.push_str(class);
        self
    }

    pub fn add_if(mut self, class: &str, condition: bool) -> Self {
        if condition {
            self = self.add(class);
        }
        self
    }
}

impl VElement {
    pub fn new(tag: &str) -> Self {
        Self {
            tag: tag.to_string(),
            key: None,
            component_type: None,
            attributes: HashMap::new(),
            children: Vec::new(),
            style: Style::new(),
            class: Classes::new(),
            event_handlers: HashMap::new(),
            inner_html: None,
            element_ref: None,
            dynamic_attributes: Vec::new(),
            dynamic_styles: Vec::new(),
            dynamic_classes: Vec::new(),
        }
    }

    /// Add an attribute to the element.
    /// Accepts both direct values and `Option<T>` values.
    /// When the value is `Some(v)`, the attribute is added with value `v`.
    /// When the value is `None`, the attribute is not added (this allows conditional attributes).
    pub fn attr(mut self, name: &str, value: impl IntoAttrValue) -> Self {
        if let Some(v) = value.into_attr_value() {
            self.attributes.insert(name.to_string(), v);
        }
        self
    }

    pub fn apply_attr(mut self, name: &str, value: impl IntoDynamicAttr) -> Self {
        value.apply_to_element(&mut self, name);
        self
    }

    pub fn apply_class(mut self, value: impl IntoClassValue) -> Self {
        value.apply_to(&mut self);
        self
    }

    pub fn apply_style(mut self, value: impl IntoStyleValue) -> Self {
        value.apply_to(&mut self);
        self
    }

    /// Add an optional attribute to the element.
    /// This is a convenience method that is equivalent to calling `attr` with an `Option<T>` value.
    /// When the value is `Some(v)`, the attribute is added with value `v`.
    /// When the value is `None`, the attribute is not added.
    pub fn attr_opt<T: ToString>(mut self, name: &str, value: Option<T>) -> Self {
        if let Some(v) = value {
            self.attributes.insert(name.to_string(), v.to_string());
        }
        self
    }

    /// Set the element's identity for the differ. `AsRef<str>` takes the
    /// `String` the rsx `key:` attribute stringifies its expression into as
    /// well as `&str` callers, so every key form ends up as one identity.
    pub fn key(mut self, key: impl AsRef<str>) -> Self {
        self.key = Some(key.as_ref().to_string());
        self
    }

    pub fn child(mut self, child: VNode) -> Self {
        push_flattened(&mut self.children, child);
        self
    }

    pub fn children(mut self, children: Vec<VNode>) -> Self {
        for child in children {
            push_flattened(&mut self.children, child);
        }
        self
    }

    pub fn style(mut self, style: impl Into<Style>) -> Self {
        self.style = style.into();
        self
    }

    pub fn class(mut self, class: impl Into<Classes>) -> Self {
        self.class = class.into();
        self
    }

    pub fn on_event(
        mut self,
        event: &str,
        handler: impl FnMut(Box<dyn EventData>) + 'static,
    ) -> Self {
        self.event_handlers
            .insert(event.to_string(), Rc::new(RefCell::new(handler)));
        self
    }

    pub fn on_click(self, mut handler: impl FnMut(crate::events::MouseEvent) + 'static) -> Self {
        self.on_event("click", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::MouseEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_dblclick(self, mut handler: impl FnMut(crate::events::MouseEvent) + 'static) -> Self {
        self.on_event("dblclick", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::MouseEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_mousedown(
        self,
        mut handler: impl FnMut(crate::events::MouseEvent) + 'static,
    ) -> Self {
        self.on_event("mousedown", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::MouseEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_mouseup(self, mut handler: impl FnMut(crate::events::MouseEvent) + 'static) -> Self {
        self.on_event("mouseup", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::MouseEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_mousemove(
        self,
        mut handler: impl FnMut(crate::events::MouseEvent) + 'static,
    ) -> Self {
        self.on_event("mousemove", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::MouseEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_mouseenter(
        self,
        mut handler: impl FnMut(crate::events::MouseEvent) + 'static,
    ) -> Self {
        self.on_event("mouseenter", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::MouseEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_mouseleave(
        self,
        mut handler: impl FnMut(crate::events::MouseEvent) + 'static,
    ) -> Self {
        self.on_event("mouseleave", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::MouseEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_keydown(
        self,
        mut handler: impl FnMut(crate::events::KeyboardEvent) + 'static,
    ) -> Self {
        self.on_event("keydown", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::KeyboardEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_keyup(self, mut handler: impl FnMut(crate::events::KeyboardEvent) + 'static) -> Self {
        self.on_event("keyup", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::KeyboardEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_keypress(
        self,
        mut handler: impl FnMut(crate::events::KeyboardEvent) + 'static,
    ) -> Self {
        self.on_event("keypress", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::KeyboardEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_input(self, mut handler: impl FnMut(crate::events::InputEvent) + 'static) -> Self {
        self.on_event("input", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::InputEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_change(self, mut handler: impl FnMut(crate::events::ChangeEvent) + 'static) -> Self {
        self.on_event("change", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::ChangeEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_focus(self, mut handler: impl FnMut(crate::events::FocusEvent) + 'static) -> Self {
        self.on_event("focus", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::FocusEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_blur(self, mut handler: impl FnMut(crate::events::FocusEvent) + 'static) -> Self {
        self.on_event("blur", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::FocusEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_submit(self, mut handler: impl FnMut(crate::events::SubmitEvent) + 'static) -> Self {
        self.on_event("submit", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::SubmitEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_wheel(self, mut handler: impl FnMut(crate::events::WheelEvent) + 'static) -> Self {
        self.on_event("wheel", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::WheelEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_dragstart(self, mut handler: impl FnMut(crate::events::DragEvent) + 'static) -> Self {
        self.on_event("dragstart", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::DragEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_dragend(self, mut handler: impl FnMut(crate::events::DragEvent) + 'static) -> Self {
        self.on_event("dragend", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::DragEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_dragover(self, mut handler: impl FnMut(crate::events::DragEvent) + 'static) -> Self {
        self.on_event("dragover", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::DragEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_dragleave(self, mut handler: impl FnMut(crate::events::DragEvent) + 'static) -> Self {
        self.on_event("dragleave", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::DragEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_drop(self, mut handler: impl FnMut(crate::events::DragEvent) + 'static) -> Self {
        self.on_event("drop", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::DragEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_touchstart(
        self,
        mut handler: impl FnMut(crate::events::TouchEvent) + 'static,
    ) -> Self {
        self.on_event("touchstart", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::TouchEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_touchmove(
        self,
        mut handler: impl FnMut(crate::events::TouchEvent) + 'static,
    ) -> Self {
        self.on_event("touchmove", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::TouchEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_touchend(self, mut handler: impl FnMut(crate::events::TouchEvent) + 'static) -> Self {
        self.on_event("touchend", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::TouchEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_touchcancel(
        self,
        mut handler: impl FnMut(crate::events::TouchEvent) + 'static,
    ) -> Self {
        self.on_event("touchcancel", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::TouchEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_pointerdown(
        self,
        mut handler: impl FnMut(crate::events::PointerEvent) + 'static,
    ) -> Self {
        self.on_event("pointerdown", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::PointerEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_pointerup(
        self,
        mut handler: impl FnMut(crate::events::PointerEvent) + 'static,
    ) -> Self {
        self.on_event("pointerup", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::PointerEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_pointermove(
        self,
        mut handler: impl FnMut(crate::events::PointerEvent) + 'static,
    ) -> Self {
        self.on_event("pointermove", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::PointerEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_pointerenter(
        self,
        mut handler: impl FnMut(crate::events::PointerEvent) + 'static,
    ) -> Self {
        self.on_event("pointerenter", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::PointerEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_pointerleave(
        self,
        mut handler: impl FnMut(crate::events::PointerEvent) + 'static,
    ) -> Self {
        self.on_event("pointerleave", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::PointerEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_pointerover(
        self,
        mut handler: impl FnMut(crate::events::PointerEvent) + 'static,
    ) -> Self {
        self.on_event("pointerover", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::PointerEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_pointerout(
        self,
        mut handler: impl FnMut(crate::events::PointerEvent) + 'static,
    ) -> Self {
        self.on_event("pointerout", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::PointerEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_transitionend(
        self,
        mut handler: impl FnMut(crate::events::TransitionEvent) + 'static,
    ) -> Self {
        self.on_event("transitionend", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::TransitionEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_animationstart(
        self,
        mut handler: impl FnMut(crate::events::AnimationEvent) + 'static,
    ) -> Self {
        self.on_event("animationstart", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::AnimationEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_animationend(
        self,
        mut handler: impl FnMut(crate::events::AnimationEvent) + 'static,
    ) -> Self {
        self.on_event("animationend", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::AnimationEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_animationiteration(
        self,
        mut handler: impl FnMut(crate::events::AnimationEvent) + 'static,
    ) -> Self {
        self.on_event("animationiteration", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::AnimationEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn on_scroll(self, mut handler: impl FnMut(crate::events::GenericEvent) + 'static) -> Self {
        self.on_event("scroll", move |e: Box<dyn EventData>| {
            if let Some(event) = e.as_any().downcast_ref::<crate::events::GenericEvent>() {
                handler(event.clone());
            }
        })
    }

    pub fn with_css_var(mut self, name: &str, value: &str) -> Self {
        let var_name = if name.starts_with("--") {
            name.to_string()
        } else {
            format!("--{}", name)
        };
        self.style.css_variables.push((var_name, value.to_string()));
        self
    }

    /// Set inner HTML directly (dangerously, equivalent to React's dangerouslySetInnerHTML).
    ///
    /// This bypasses all HTML escaping and XSS sanitization. Only use with
    /// trusted content. For SVG, use [`safe_svg`] instead.
    pub fn dangerous_inner_html(mut self, html: impl Into<String>) -> Self {
        self.inner_html = Some(html.into());
        self
    }

    /// Set inner HTML from a sanitized SVG content.
    ///
    /// This is the safe alternative to [`dangerous_inner_html`] for SVG content.
    /// The `SafeSvg` wrapper ensures that the SVG has been sanitized
    /// to remove potentially dangerous elements and attributes.
    ///
    /// # Example
    ///
    /// ```
    /// use tairitsu_vdom::{VElement, svg::SafeSvg};
    ///
    /// let svg = SafeSvg::new(r#"<svg><circle cx="50" cy="50" r="40"/></svg>"#);
    /// let element = VElement::new("div").safe_svg(svg);
    /// ```
    pub fn safe_svg(mut self, svg: SafeSvg) -> Self {
        self.inner_html = Some(svg.into_content());
        self
    }

    /// Attach a type-erased reference to this element.
    ///
    /// After the VDOM tree is mounted, `ref_` will be populated with the
    /// platform's native element handle:
    ///
    /// | Platform | Stored type inside `Box<dyn Any>` |
    /// |----------|--------------------------------------|
    /// | `tairitsu_web` (wasm32) | `WitElement` |
    /// | Mock/test | Implementation-defined |
    ///
    /// Use [`resolve_element_ref()`](crate::resolve_element_ref) to safely extract
    /// a [`DomHandle`](crate::DomHandle). Avoid manual `downcast_ref`.
    ///
    /// # Example
    ///
    /// ```
    /// use std::{cell::RefCell, rc::Rc};
    /// use tairitsu_vdom::VElement;
    ///
    /// let ref_handle: Rc<RefCell<Option<Box<dyn std::any::Any>>>> = Rc::new(RefCell::new(None));
    /// let element = VElement::new("div").ref_(ref_handle);
    /// ```
    pub fn ref_(mut self, element_ref: AnyElementRef) -> Self {
        self.element_ref = Some(element_ref);
        self
    }

    pub fn dynamic_attr<F>(mut self, name: &str, compute: F) -> Self
    where
        F: FnMut() -> String + 'static,
    {
        self.dynamic_attributes
            .push((name.to_string(), Rc::new(RefCell::new(compute))));
        self
    }

    pub fn dynamic_style<F>(mut self, name: &str, compute: F) -> Self
    where
        F: FnMut() -> String + 'static,
    {
        self.dynamic_styles
            .push((name.to_string(), Rc::new(RefCell::new(compute))));
        self
    }

    pub fn dynamic_class<F>(mut self, compute: F) -> Self
    where
        F: FnMut() -> String + 'static,
    {
        self.dynamic_classes.push(Rc::new(RefCell::new(compute)));
        self
    }
}

impl From<&str> for Classes {
    fn from(s: &str) -> Self {
        Classes::new().add(s)
    }
}

impl From<String> for Classes {
    fn from(s: String) -> Self {
        Classes::new().add(&s)
    }
}

impl From<&str> for Style {
    fn from(s: &str) -> Self {
        let mut style = Style::new();
        for part in s.split(';') {
            let part = part.trim();
            if !part.is_empty() {
                if let Some((name, value)) = part.split_once(':') {
                    style = style.add(name.trim(), value.trim());
                } else {
                    tracing::warn!(
                        "Style::from: skipping malformed entry (missing ':'): {:?}",
                        part
                    );
                }
            }
        }
        style
    }
}

impl From<String> for Style {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}

impl From<Option<String>> for Style {
    fn from(s: Option<String>) -> Self {
        match s {
            Some(style) => Self::from(style),
            None => Self::default(),
        }
    }
}

impl VText {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
        }
    }
}

/// Create a text [`VNode`].
pub fn txt(s: &str) -> VNode {
    VNode::Text(VText::new(s))
}

pub fn dynamic_text<F>(initial: String, compute: F) -> VNode
where
    F: FnMut() -> String + 'static,
{
    VNode::DynamicText(DynamicText::new(initial, compute))
}

/// Create an element builder (shorthand for [`VElement::new`]).
pub fn el(tag: &str) -> VElement {
    VElement::new(tag)
}

impl VNode {
    /// Stamp a component's type on the root element this node is, and return
    /// it. The component macro wraps every component body in this so the
    /// differ can tell two components that render the same tag apart (see
    /// VElement::component_type). Fragments, text and dynamic text have no
    /// single root to stamp and come back unchanged.
    pub fn with_component_type(mut self, component_type: &'static str) -> Self {
        if let VNode::Element(elem) = &mut self {
            elem.component_type = Some(component_type);
        }
        self
    }

    /// Creates an empty text node
    pub fn empty() -> Self {
        VNode::Text(VText::new(""))
    }

    /// 根 vnode 挂载后的「宿主子节点数」：Element 是 children.len()
    /// （属性/文本不是子节点），Fragment 是 children.len()（展开挂载），
    /// Text/DynamicText 挂载为单个文本节点（0 子节点）。
    /// reconcile 守卫用它和 DOM 实测子数对账。
    pub fn mounted_child_count(&self) -> usize {
        match self {
            VNode::Element(el) => el.children.len(),
            VNode::Fragment(children) => children.len(),
            VNode::Text(_) | VNode::DynamicText(_) => 0,
        }
    }

    /// Render this VNode tree to an HTML string for server-side rendering.
    ///
    /// Event handlers are omitted since they only work in the browser.
    /// The output can be injected into `<div id="app">…</div>` so the
    /// client-side WASM can hydrate the pre-rendered markup.
    pub fn render_to_html(&self) -> String {
        let mut buf = String::new();
        self.write_html(&mut buf);
        buf
    }

    fn write_html(&self, buf: &mut String) {
        match self {
            VNode::Text(t) => {
                html_escape_into(buf, &t.text);
            }
            VNode::Element(el) => {
                buf.push('<');
                buf.push_str(&el.tag);

                // id and other attributes (sorted for deterministic output)
                let mut attrs: Vec<_> = el.attributes.iter().collect();
                attrs.sort_by(|a, b| a.0.cmp(b.0));
                for (name, value) in attrs {
                    buf.push(' ');
                    buf.push_str(name);
                    buf.push_str("=\"");
                    html_escape_attr_into(buf, value);
                    buf.push('"');
                }

                // class
                if !el.class.static_classes.is_empty() {
                    buf.push_str(" class=\"");
                    html_escape_attr_into(buf, &el.class.static_classes);
                    buf.push('"');
                }

                // style
                let style_str = el.style.to_string();
                if !style_str.is_empty() {
                    buf.push_str(" style=\"");
                    html_escape_attr_into(buf, &style_str);
                    buf.push('"');
                }

                buf.push('>');

                // Void elements have no children / closing tag
                if is_void_element(&el.tag) {
                    return;
                }

                if let Some(inner) = &el.inner_html {
                    // inner_html is already raw HTML (e.g. sanitized SVG)
                    buf.push_str(inner);
                } else {
                    for child in &el.children {
                        child.write_html(buf);
                    }
                }

                buf.push_str("</");
                buf.push_str(&el.tag);
                buf.push('>');
            }
            VNode::Fragment(children) => {
                for child in children {
                    child.write_html(buf);
                }
            }
            VNode::DynamicText(dt) => {
                html_escape_into(buf, &dt.initial);
            }
        }
    }
}

/// HTML-escape text content.
fn html_escape_into(buf: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => buf.push_str("&amp;"),
            '<' => buf.push_str("&lt;"),
            '>' => buf.push_str("&gt;"),
            _ => buf.push(ch),
        }
    }
}

/// HTML-escape an attribute value.
fn html_escape_attr_into(buf: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => buf.push_str("&amp;"),
            '"' => buf.push_str("&quot;"),
            '\'' => buf.push_str("&#39;"),
            '<' => buf.push_str("&lt;"),
            '>' => buf.push_str("&gt;"),
            _ => buf.push(ch),
        }
    }
}

/// Returns true for HTML void elements that must not have a closing tag.
fn is_void_element(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// Trait for types that can be converted into a [`VNode`] child.
///
/// Implemented for `VNode`, `String`, `&str`, `&String`, and `Signal<T>`.
/// When a `Signal<T>` is used, it automatically creates a [`DynamicText`] node
/// that updates the DOM directly when the signal changes — no full re-render needed.
///
/// The `rsx!` macro uses this trait automatically for `{expr}` children.
pub trait IntoVNodeChild {
    fn into_vnode_child(self) -> VNode;
}

impl IntoVNodeChild for VNode {
    fn into_vnode_child(self) -> VNode {
        self
    }
}

impl IntoVNodeChild for String {
    fn into_vnode_child(self) -> VNode {
        VNode::Text(VText::new(&self))
    }
}

impl IntoVNodeChild for &str {
    fn into_vnode_child(self) -> VNode {
        VNode::Text(VText::new(self))
    }
}

impl IntoVNodeChild for &String {
    fn into_vnode_child(self) -> VNode {
        VNode::Text(VText::new(self))
    }
}

impl IntoVNodeChild for u32 {
    fn into_vnode_child(self) -> VNode {
        VNode::Text(VText::new(&self.to_string()))
    }
}

impl IntoVNodeChild for usize {
    fn into_vnode_child(self) -> VNode {
        VNode::Text(VText::new(&self.to_string()))
    }
}

impl IntoVNodeChild for i32 {
    fn into_vnode_child(self) -> VNode {
        VNode::Text(VText::new(&self.to_string()))
    }
}

impl IntoVNodeChild for f64 {
    fn into_vnode_child(self) -> VNode {
        VNode::Text(VText::new(&self.to_string()))
    }
}

impl<T: Clone + std::string::ToString + 'static> IntoVNodeChild for crate::reactive::Signal<T> {
    fn into_vnode_child(self) -> VNode {
        let initial = self.get().to_string();
        let signal = self.clone();
        dynamic_text(initial, move || signal.get().to_string())
    }
}

pub trait IntoDynamicAttr {
    fn apply_to_element(self, element: &mut VElement, name: &str);
}

impl IntoDynamicAttr for String {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element.attributes.insert(name.to_string(), self);
    }
}

impl IntoDynamicAttr for &str {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

impl IntoDynamicAttr for Option<String> {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        if let Some(v) = self {
            element.attributes.insert(name.to_string(), v);
        }
    }
}

impl IntoDynamicAttr for bool {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        if self {
            element
                .attributes
                .insert(name.to_string(), name.to_string());
        }
    }
}

impl IntoDynamicAttr for &String {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element.attributes.insert(name.to_string(), self.clone());
    }
}

impl IntoDynamicAttr for Option<&str> {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        if let Some(v) = self {
            element.attributes.insert(name.to_string(), v.to_string());
        }
    }
}

impl IntoDynamicAttr for i32 {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

impl IntoDynamicAttr for i64 {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

impl IntoDynamicAttr for u32 {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

impl IntoDynamicAttr for u64 {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

impl IntoDynamicAttr for usize {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

impl IntoDynamicAttr for f64 {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

impl IntoDynamicAttr for f32 {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .attributes
            .insert(name.to_string(), self.to_string());
    }
}

pub struct Dyn<F: FnMut() -> String + 'static>(pub F);

impl<F: FnMut() -> String + 'static> IntoDynamicAttr for Dyn<F> {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        element
            .dynamic_attributes
            .push((name.to_string(), Rc::new(RefCell::new(self.0))));
    }
}

impl<T: Clone + std::string::ToString + 'static> IntoDynamicAttr for crate::reactive::Signal<T> {
    fn apply_to_element(self, element: &mut VElement, name: &str) {
        let signal = self.clone();
        element.dynamic_attributes.push((
            name.to_string(),
            Rc::new(RefCell::new(move || signal.get().to_string())),
        ));
    }
}

pub trait IntoClassValue {
    fn apply_to(self, element: &mut VElement);
}

impl IntoClassValue for Classes {
    fn apply_to(self, element: &mut VElement) {
        element.class = self;
    }
}

impl IntoClassValue for &str {
    fn apply_to(self, element: &mut VElement) {
        element.class = Classes::from(self);
    }
}

impl IntoClassValue for String {
    fn apply_to(self, element: &mut VElement) {
        element.class = Classes::from(self.as_str());
    }
}

impl<F: FnMut() -> String + 'static> IntoClassValue for Dyn<F> {
    fn apply_to(self, element: &mut VElement) {
        element.dynamic_classes.push(Rc::new(RefCell::new(self.0)));
    }
}

impl<T: Clone + std::string::ToString + 'static> IntoClassValue for crate::reactive::Signal<T> {
    fn apply_to(self, element: &mut VElement) {
        let signal = self.clone();
        element
            .dynamic_classes
            .push(Rc::new(RefCell::new(move || signal.get().to_string())));
    }
}

pub trait IntoStyleValue {
    fn apply_to(self, element: &mut VElement);
}

impl IntoStyleValue for Style {
    fn apply_to(self, element: &mut VElement) {
        element.style = self;
    }
}

impl IntoStyleValue for &str {
    fn apply_to(self, element: &mut VElement) {
        element.style = Style::from(self);
    }
}

impl IntoStyleValue for String {
    fn apply_to(self, element: &mut VElement) {
        element.style = Style::from(self.as_str());
    }
}

impl IntoStyleValue for Option<String> {
    fn apply_to(self, element: &mut VElement) {
        if let Some(s) = self {
            element.style = Style::from(s.as_str());
        }
    }
}

impl<F: FnMut() -> String + 'static> IntoStyleValue for Dyn<F> {
    fn apply_to(self, element: &mut VElement) {
        element
            .dynamic_styles
            .push(("cssText".to_string(), Rc::new(RefCell::new(self.0))));
    }
}

impl<T: Clone + std::string::ToString + 'static> IntoStyleValue for crate::reactive::Signal<T> {
    fn apply_to(self, element: &mut VElement) {
        let signal = self.clone();
        element.dynamic_styles.push((
            "cssText".to_string(),
            Rc::new(RefCell::new(move || signal.get().to_string())),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_child_flattens_fragment() {
        // rsx expands `for`/`if` blocks into a fragment child. The element's
        // child list must stay positionally aligned with the DOM, so the
        // fragment has to be transparent here rather than a single entry.
        let el = VElement::new("ul").child(VNode::Fragment(vec![
            VNode::Element(Box::new(VElement::new("li"))),
            VNode::Element(Box::new(VElement::new("li"))),
        ]));
        assert_eq!(el.children.len(), 2);
        assert!(matches!(el.children[0], VNode::Element(_)));
    }

    #[test]
    fn test_children_flattens_nested_fragments() {
        let el = VElement::new("div").children(vec![
            VNode::Text(VText::new("a")),
            VNode::Fragment(vec![
                VNode::Text(VText::new("b")),
                VNode::Fragment(vec![VNode::Text(VText::new("c"))]),
            ]),
        ]);
        let texts: Vec<&str> = el
            .children
            .iter()
            .map(|c| match c {
                VNode::Text(t) => t.text.as_str(),
                other => panic!("expected text, got {other:?}"),
            })
            .collect();
        assert_eq!(texts, ["a", "b", "c"]);
    }

    #[test]
    fn test_empty_fragment_child_adds_nothing() {
        // Matches the renderer: a fragment with no members appends no nodes.
        let el = VElement::new("div").child(VNode::Fragment(Vec::new()));
        assert!(el.children.is_empty());
    }

    #[test]
    fn test_velement_clone_preserves_element_ref() {
        let mut el = VElement::new("div");
        el.element_ref = Some(Rc::new(RefCell::new(Some(Box::new(42u64)))));
        let cloned = el.clone();
        assert!(
            cloned.element_ref.is_some(),
            "Clone should preserve element_ref"
        );
    }

    #[test]
    fn test_velement_clone_is_independent_ref() {
        let mut el = VElement::new("div");
        el.element_ref = Some(Rc::new(RefCell::new(Some(Box::new(42u64)))));
        let cloned = el.clone();
        // Both original and clone should have a valid element_ref
        assert!(el.element_ref.is_some());
        assert!(cloned.element_ref.is_some());
    }

    #[test]
    fn test_velement_without_ref_clone() {
        let el = VElement::new("span");
        let cloned = el.clone();
        assert!(cloned.element_ref.is_none());
    }

    #[test]
    fn test_velement_eq_different_event_handlers() {
        let a = VElement::new("button").on_event("click", |_| {});
        let b = VElement::new("button");
        assert_ne!(
            a, b,
            "element with click handler should not equal one without"
        );
    }

    #[test]
    fn test_velement_eq_same_event_handlers() {
        let a = VElement::new("button")
            .on_event("click", |_| {})
            .on_event("mouseover", |_| {});
        let b = VElement::new("button")
            .on_event("click", |_| {})
            .on_event("mouseover", |_| {});
        assert_eq!(
            a, b,
            "elements with same event handler keys should be equal"
        );
    }

    #[test]
    fn test_velement_eq_different_handler_keys() {
        let a = VElement::new("button")
            .on_event("click", |_| {})
            .on_event("mouseover", |_| {});
        let b = VElement::new("button")
            .on_event("click", |_| {})
            .on_event("mouseout", |_| {});
        assert_ne!(
            a, b,
            "elements with different event handler keys should not be equal"
        );
    }

    #[test]
    fn test_velement_eq_dynamic_attributes() {
        let a = VElement::new("div").dynamic_attr("data-x", || "1".to_string());
        let b = VElement::new("div");
        assert_ne!(
            a, b,
            "element with dynamic attr should not equal one without"
        );
    }

    #[test]
    fn test_dynamic_text_eq_same_initial() {
        let a = DynamicText::new("hello".into(), || "world".into());
        let b = DynamicText::new("hello".into(), || "different".into());
        // Same initial + no keys → equal (even though compute differs)
        assert_eq!(
            a, b,
            "DynamicText with same initial and no keys should be equal"
        );
    }

    #[test]
    fn test_dynamic_text_eq_different_initial() {
        let a = DynamicText::new("hello".into(), || "world".into());
        let b = DynamicText::new("bye".into(), || "world".into());
        assert_ne!(
            a, b,
            "DynamicText with different initial should not be equal"
        );
    }

    #[test]
    fn test_dynamic_text_eq_with_keys() {
        let a = DynamicText::new("hello".into(), || "val".into()).with_key("a");
        let b = DynamicText::new("hello".into(), || "val".into()).with_key("b");
        assert_ne!(a, b, "DynamicText with different keys should not be equal");
    }

    #[test]
    fn test_dynamic_text_eq_same_keys() {
        let a = DynamicText::new("hello".into(), || "val".into()).with_key("x");
        let b = DynamicText::new("hello".into(), || "val".into()).with_key("x");
        assert_eq!(a, b, "DynamicText with same keys should be equal");
    }

    #[test]
    fn test_html_render_escapes_attr_single_quote() {
        let el = VElement::new("div").attr("data-value", "it's");
        let html = VNode::Element(Box::new(el)).render_to_html();
        assert!(
            html.contains("&#39;"),
            "Single quote should be escaped: {}",
            html
        );
    }

    #[test]
    fn test_html_render_escapes_attr_double_quote() {
        let el = VElement::new("div").attr("data-value", r#"he"llo"#);
        let html = VNode::Element(Box::new(el)).render_to_html();
        assert!(
            html.contains("&quot;"),
            "Double quote should be escaped: {}",
            html
        );
    }
}
