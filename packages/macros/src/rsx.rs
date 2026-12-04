use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{
    parse::{Parse, ParseStream},
    Expr, ExprLit, Ident, Lit, LitStr, Pat, Token,
};

/// Try to parse the next token as a Rust keyword that should be treated as an
/// HTML attribute name (e.g. `type: "text"`). Rust keywords like `type`, `as`,
/// `for`, `loop` cannot be parsed as `Ident`, so the normal attribute parser
/// chokes on them. This helper peeks the most common HTML-relevant keywords
/// and, if one is found, consumes it and returns its string form.
///
/// Returns `None` if the next token is not one of the recognised keywords.
fn try_parse_keyword_attr_name(input: ParseStream) -> Option<String> {
    /// Helper macro: peek + parse a single keyword token, return its string.
    macro_rules! try_kw {
        ($($kw:ident),*) => {$(
            if input.peek(Token![$kw]) {
                let _: Token![$kw] = input.parse().ok()?;
                return Some(stringify!($kw).to_string());
            }
        )*};
    }
    try_kw!(
        // Keywords commonly used as HTML attribute names. Only actual Rust
        // keyword tokens (not literals like `true`/`false`) can be peeked via
        // `Token![]`. `Self`, `crate`, `super` are parsed as idents by syn.
        type, as, for, in, ref, self, dyn, fn, mod, mut, pub, static, struct, trait, use, where,
        abstract, async, await, become, box, const, continue, do, else, enum, extern, final, if,
        impl, let, loop, match, move, override, priv, return, try, typeof, unsafe, unsized,
        virtual, while, yield, macro
    );
    None
}

pub struct RsxElement {
    pub tag: Ident,
    pub attrs: Vec<RsxAttr>,
    pub children: Vec<RsxChild>,
}

pub enum RsxAttr {
    Class(Expr),
    Style(Expr),
    Id(Expr),
    Onclick(Expr),
    InnerHtml(Expr), // dangerous_inner_html attribute
    Ref(Expr),       // ref_ attribute for element references
    /// `key: "id"` — the element's identity for the differ, NOT an HTML
    /// attribute. It routes to `VElement::key` so that two different
    /// components rendering the same tag into the same slot are replaced
    /// instead of being patched into each other (see `diff_element`).
    Key(Expr),
    Other {
        name: String,
        value: Expr,
    },
}

pub enum RsxChild {
    Text(LitStr),
    Element(RsxElement),
    Dynamic(Expr),
    Spread(Expr), // ..expr syntax for spreading Vec<VNode>
    If(RsxIf),
    Match(RsxMatch),
    For(Box<RsxFor>),
}

/// Root content of an rsx! macro
pub enum RsxRoot {
    Element(RsxElement),
    Fragment(Vec<RsxChild>), // Multiple root elements
    If(RsxIf),
    Match(RsxMatch),
    For(Box<RsxFor>),
}

/// If expression with rsx body
pub struct RsxIf {
    pub condition: Expr,
    pub then_branch: Vec<RsxChild>,
    pub else_branch: Option<RsxElse>,
}

pub enum RsxElse {
    Block(Vec<RsxChild>),
    If(Box<RsxIf>),
}

/// Match expression with rsx arms
pub struct RsxMatch {
    pub scrutinee: Expr,
    pub arms: Vec<RsxMatchArm>,
}

pub struct RsxMatchArm {
    pub pattern: Pat,
    pub guard: Option<Expr>,
    pub body: Vec<RsxChild>,
}

/// For loop expression with rsx body
pub struct RsxFor {
    pub pattern: Pat,
    pub iterable: Expr,
    pub body: Vec<RsxChild>,
}

impl Parse for RsxElement {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let tag: Ident = input.parse()?;
        let mut attrs = Vec::new();
        let mut children = Vec::new();

        if input.peek(syn::token::Brace) {
            let content;
            syn::braced!(content in input);

            while !content.is_empty() {
                // Check for attribute pattern (name: value) or shorthand (name,)
                let fork = content.fork();
                let is_attr = if fork.peek(LitStr) {
                    fork.parse::<LitStr>().is_ok() && fork.peek(Token![:])
                } else if fork.peek(Ident) {
                    fork.parse::<Ident>().is_ok()
                        && (fork.peek(Token![:]) || fork.peek(Token![,]) || fork.is_empty())
                } else {
                    // Rust keywords (type, as, for, …) cannot be parsed as
                    // `Ident`, so check them separately. A keyword followed by
                    // `:` or `,` is treated as an attribute name.
                    let fork2 = content.fork();
                    let kw_name = try_parse_keyword_attr_name(&fork2);
                    kw_name.is_some()
                        && (fork2.peek(Token![:]) || fork2.peek(Token![,]) || fork2.is_empty())
                };

                if is_attr {
                    // Check for shorthand syntax: identifier, or identifier }
                    let is_shorthand = content.peek(Ident) && {
                        let fork = content.fork();
                        fork.parse::<Ident>().ok();
                        !fork.peek(Token![:]) && (fork.peek(Token![,]) || fork.is_empty())
                    };

                    let name = if content.peek(LitStr) {
                        let lit: LitStr = content.parse()?;
                        lit.value()
                    } else if content.peek(Ident) {
                        let name: Ident = content.parse()?;
                        name.to_string()
                    } else {
                        // Rust keyword attribute name (e.g. `type`, `as`).
                        try_parse_keyword_attr_name(&content).ok_or_else(|| {
                            syn::Error::new(content.span(), "expected attribute name")
                        })?
                    };

                    // For non-shorthand, consume the colon
                    if !is_shorthand {
                        content.parse::<Token![:]>()?;
                    }

                    let attr = if is_shorthand {
                        // Shorthand: name, means name: name
                        let value: Expr = match syn::parse_str(&name) {
                            Ok(e) => e,
                            Err(_) => syn::parse_quote!(#name),
                        };
                        RsxAttr::Other {
                            name: name.clone(),
                            value,
                        }
                    } else {
                        match name.as_str() {
                            "class" => RsxAttr::Class(content.parse()?),
                            "style" => RsxAttr::Style(content.parse()?),
                            "id" => RsxAttr::Id(content.parse()?),
                            "onclick" => RsxAttr::Onclick(content.parse()?),
                            "dangerous_inner_html" => RsxAttr::InnerHtml(content.parse()?),
                            "ref_" => RsxAttr::Ref(content.parse()?),
                            "key" => RsxAttr::Key(content.parse()?),
                            _ => RsxAttr::Other {
                                name,
                                value: content.parse()?,
                            },
                        }
                    };
                    attrs.push(attr);
                } else if content.peek(LitStr) {
                    let text: LitStr = content.parse()?;
                    children.push(RsxChild::Text(text));
                } else if content.peek(Token![,]) {
                    content.parse::<Token![,]>()?;
                } else if content.peek(Token![..]) {
                    content.parse::<Token![..]>()?;
                    let expr: Expr = content.parse()?;
                    children.push(RsxChild::Spread(expr));
                } else if content.peek(syn::token::Brace) {
                    let expr: Expr = content.parse()?;
                    children.push(RsxChild::Dynamic(expr));
                } else if content.peek(Token![if]) {
                    let rsx_if: RsxIf = content.parse()?;
                    children.push(RsxChild::If(rsx_if));
                } else if content.peek(Token![match]) {
                    let rsx_match: RsxMatch = content.parse()?;
                    children.push(RsxChild::Match(rsx_match));
                } else if content.peek(Token![for]) {
                    let rsx_for: RsxFor = content.parse()?;
                    children.push(RsxChild::For(Box::new(rsx_for)));
                } else if content.peek(Ident) {
                    let elem: RsxElement = content.parse()?;
                    children.push(RsxChild::Element(elem));
                } else {
                    break;
                }
            }
        }

        Ok(RsxElement {
            tag,
            attrs,
            children,
        })
    }
}

impl Parse for RsxRoot {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.peek(Token![if]) {
            Ok(RsxRoot::If(input.parse()?))
        } else if input.peek(Token![match]) {
            Ok(RsxRoot::Match(input.parse()?))
        } else if input.peek(Token![for]) {
            Ok(RsxRoot::For(Box::new(input.parse()?)))
        } else if input.peek(syn::token::Brace) {
            let first_expr: Expr = input.parse()?;
            let first_child = RsxChild::Dynamic(first_expr);

            if !input.is_empty()
                && (input.peek(Ident)
                    || input.peek(Token![if])
                    || input.peek(Token![match])
                    || input.peek(Token![for])
                    || input.peek(syn::token::Brace))
            {
                let mut children = vec![first_child];
                while !input.is_empty() {
                    if input.peek(Ident) {
                        children.push(RsxChild::Element(input.parse()?));
                    } else if input.peek(Token![if]) {
                        children.push(RsxChild::If(input.parse()?));
                    } else if input.peek(Token![match]) {
                        children.push(RsxChild::Match(input.parse()?));
                    } else if input.peek(Token![for]) {
                        children.push(RsxChild::For(Box::new(input.parse()?)));
                    } else if input.peek(syn::token::Brace) {
                        let expr: Expr = input.parse()?;
                        children.push(RsxChild::Dynamic(expr));
                    } else {
                        break;
                    }
                }
                Ok(RsxRoot::Fragment(children))
            } else {
                Ok(RsxRoot::Fragment(vec![first_child]))
            }
        } else if input.peek(Ident) {
            let first: RsxElement = input.parse()?;

            if !input.is_empty()
                && (input.peek(Ident)
                    || input.peek(Token![if])
                    || input.peek(Token![match])
                    || input.peek(Token![for])
                    || input.peek(syn::token::Brace))
            {
                let mut children = vec![RsxChild::Element(first)];
                while !input.is_empty() {
                    if input.peek(Ident) {
                        children.push(RsxChild::Element(input.parse()?));
                    } else if input.peek(Token![if]) {
                        children.push(RsxChild::If(input.parse()?));
                    } else if input.peek(Token![match]) {
                        children.push(RsxChild::Match(input.parse()?));
                    } else if input.peek(Token![for]) {
                        children.push(RsxChild::For(Box::new(input.parse()?)));
                    } else if input.peek(syn::token::Brace) {
                        let expr: Expr = input.parse()?;
                        children.push(RsxChild::Dynamic(expr));
                    } else {
                        break;
                    }
                }
                Ok(RsxRoot::Fragment(children))
            } else {
                Ok(RsxRoot::Element(first))
            }
        } else {
            Err(syn::Error::new(
                input.span(),
                "Expected element, braced expression, or control flow",
            ))
        }
    }
}

impl Parse for RsxIf {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![if]>()?;
        // Use parse_without_eager_brace to prevent parsing { as struct literal
        let condition: Expr = Expr::parse_without_eager_brace(input)?;

        let content;
        syn::braced!(content in input);
        let then_branch = parse_rsx_children(&content)?;

        let else_branch = if input.peek(Token![else]) {
            input.parse::<Token![else]>()?;
            if input.peek(Token![if]) {
                Some(RsxElse::If(Box::new(input.parse()?)))
            } else {
                let else_content;
                syn::braced!(else_content in input);
                Some(RsxElse::Block(parse_rsx_children(&else_content)?))
            }
        } else {
            None
        };

        Ok(RsxIf {
            condition,
            then_branch,
            else_branch,
        })
    }
}

impl Parse for RsxMatch {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![match]>()?;
        // Use parse_without_eager_brace to prevent parsing { as struct literal
        let scrutinee: Expr = Expr::parse_without_eager_brace(input)?;

        let content;
        syn::braced!(content in input);
        let mut arms = Vec::new();
        while !content.is_empty() {
            let arm = parse_rsx_match_arm(&content)?;
            arms.push(arm);
            if content.peek(Token![,]) {
                content.parse::<Token![,]>()?;
            }
        }
        Ok(RsxMatch { scrutinee, arms })
    }
}

impl Parse for RsxFor {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        input.parse::<Token![for]>()?;
        let pattern: Pat = syn::Pat::parse_single(input)?;
        input.parse::<Token![in]>()?;
        let iterable: Expr = input.parse()?;

        let content;
        syn::braced!(content in input);
        let body = parse_rsx_children(&content)?;

        Ok(RsxFor {
            pattern,
            iterable,
            body,
        })
    }
}

fn parse_rsx_match_arm(input: ParseStream) -> syn::Result<RsxMatchArm> {
    // Parse pattern - use PatType which handles various pattern forms
    let pattern: Pat = syn::Pat::parse_single(input)?;

    let guard = if input.peek(Token![if]) {
        input.parse::<Token![if]>()?;
        Some(input.parse()?)
    } else {
        None
    };

    input.parse::<Token![=>]>()?;

    let body = if input.peek(syn::token::Brace) {
        let content;
        syn::braced!(content in input);
        parse_rsx_children(&content)?
    } else {
        let expr: Expr = input.parse()?;
        vec![RsxChild::Dynamic(expr)]
    };

    Ok(RsxMatchArm {
        pattern,
        guard,
        body,
    })
}

fn parse_rsx_children(content: &syn::parse::ParseBuffer) -> syn::Result<Vec<RsxChild>> {
    let mut children = Vec::new();
    while !content.is_empty() {
        let fork = content.fork();
        let is_attr = if fork.peek(LitStr) {
            fork.parse::<LitStr>().is_ok() && fork.peek(Token![:])
        } else if fork.peek(Ident) {
            fork.parse::<Ident>().is_ok() && fork.peek(Token![:])
        } else {
            false
        };

        if is_attr {
            if content.peek(LitStr) {
                content.parse::<LitStr>()?;
            } else {
                content.parse::<Ident>()?;
            }
            content.parse::<Token![:]>()?;
            content.parse::<Expr>()?;
        } else if content.peek(LitStr) {
            children.push(RsxChild::Text(content.parse()?));
        } else if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        } else if content.peek(Token![..]) {
            content.parse::<Token![..]>()?;
            children.push(RsxChild::Spread(content.parse()?));
        } else if content.peek(syn::token::Brace) {
            children.push(RsxChild::Dynamic(content.parse()?));
        } else if content.peek(Token![if]) {
            children.push(RsxChild::If(content.parse()?));
        } else if content.peek(Token![match]) {
            children.push(RsxChild::Match(content.parse()?));
        } else if content.peek(Token![for]) {
            children.push(RsxChild::For(Box::new(content.parse()?)));
        } else if content.peek(Ident) {
            children.push(RsxChild::Element(content.parse()?));
        } else {
            break;
        }
    }
    Ok(children)
}

pub fn expand_rsx(element: RsxElement) -> TokenStream2 {
    let tag = element.tag.clone();
    let tag_str = tag.to_string();

    // Check if this is a custom component (starts with uppercase)
    let is_custom_component = tag_str.chars().next().is_some_and(|c| c.is_uppercase());

    if is_custom_component {
        return expand_custom_component(element);
    }

    let mut event_handlers = Vec::new();
    let mut ref_attr = None;
    let mut other_attrs = Vec::new();
    let mut children_code = Vec::new();

    // Check if this is a known HTML element (lowercase tags)
    // Custom components start with uppercase
    let is_html_element = tag_str.chars().next().is_some_and(|c| c.is_lowercase());

    // List of known HTML elements that support event handlers
    let html_elements = [
        "div", "span", "p", "a", "button", "input", "textarea", "select", "form", "ul", "ol", "li",
        "table", "tr", "td", "th", "thead", "tbody", "tfoot", "h1", "h2", "h3", "h4", "h5", "h6",
        "img", "video", "audio", "canvas", "svg", "path", "rect", "circle", "line", "text",
        "header", "footer", "nav", "main", "section", "article", "aside", "label", "option",
        "optgroup", "fieldset", "legend", "progress", "meter", "details", "summary", "dialog",
        "iframe", "object", "embed", "source", "br", "hr", "wbr",
    ];
    let is_known_html =
        html_elements.contains(&tag_str.as_str()) || (is_html_element && !tag_str.contains('_'));

    for attr in element.attrs {
        match attr {
            RsxAttr::Class(expr) => {
                let class_code = interpolate_expr(expr);
                other_attrs.push(quote! { .apply_class(#class_code) });
            }
            RsxAttr::Style(expr) => {
                let style_code = interpolate_expr(expr);
                other_attrs.push(quote! { .apply_style(#style_code) });
            }
            RsxAttr::Id(expr) => {
                let expr = interpolate_expr(expr);
                other_attrs.push(quote! { .apply_attr("id", #expr) });
            }
            RsxAttr::Onclick(expr) => {
                // For onclick, we need to downcast Box<dyn EventData> to MouseEvent
                // The handler is expected to be a closure that takes MouseEvent
                event_handlers.push(quote! {
                    .on_event("click", {
                        let handler = #expr;
                        move |e: Box<dyn tairitsu_vdom::EventData>| {
                            if let Some(mouse_event) = e.as_any().downcast_ref::<tairitsu_vdom::MouseEvent>() {
                                handler(mouse_event.clone());
                            }
                        }
                    })
                });
            }
            RsxAttr::InnerHtml(expr) => {
                let expr = interpolate_expr(expr);
                other_attrs.push(quote! { .dangerous_inner_html(#expr) });
            }
            RsxAttr::Ref(expr) => {
                ref_attr = Some(expr);
            }
            RsxAttr::Key(expr) => {
                // Keys are whatever the author writes: a literal, a format!
                // or an index (`key: i` in a list, the common React shape).
                // The element's key is a String, so stringify whatever the
                // expression evaluates to.
                let key_code = interpolate_expr(expr);
                other_attrs.push(quote! { .key((#key_code).to_string()) });
            }
            RsxAttr::Other { name, value } => {
                // Only treat on_* as event handlers for known HTML elements
                if is_known_html {
                    if let Some(event_name) = name.strip_prefix("on") {
                        // Map event names to their types
                        let event_type = match event_name {
                            "click" | "mousedown" | "mouseup" | "mousemove" | "mouseenter"
                            | "mouseleave" => {
                                quote! { tairitsu_vdom::MouseEvent }
                            }
                            "keydown" | "keyup" | "keypress" => {
                                quote! { tairitsu_vdom::KeyboardEvent }
                            }
                            "input" => {
                                quote! { tairitsu_vdom::InputEvent }
                            }
                            "change" => {
                                quote! { tairitsu_vdom::ChangeEvent }
                            }
                            "focus" | "blur" => {
                                quote! { tairitsu_vdom::FocusEvent }
                            }
                            "dragstart" | "dragend" | "dragover" | "dragleave" | "drop" => {
                                quote! { tairitsu_vdom::DragEvent }
                            }
                            "wheel" => {
                                quote! { tairitsu_vdom::WheelEvent }
                            }
                            "touchstart" | "touchmove" | "touchend" | "touchcancel" => {
                                quote! { tairitsu_vdom::TouchEvent }
                            }
                            "pointerdown" | "pointerup" | "pointermove" | "pointercancel"
                            | "pointerout" | "pointerleave" | "pointerover" | "pointerenter"
                            | "gotpointercapture" | "lostpointercapture" => {
                                quote! { tairitsu_vdom::PointerEvent }
                            }
                            "transitionend" => {
                                quote! { tairitsu_vdom::TransitionEvent }
                            }
                            "animationstart" | "animationend" | "animationiteration" => {
                                quote! { tairitsu_vdom::AnimationEvent }
                            }
                            _ => {
                                // For unknown events, just pass the boxed event
                                event_handlers.push(quote! {
                                    .on_event(#event_name, {
                                        let handler = #value;
                                        move |e| {
                                            handler(e);
                                        }
                                    })
                                });
                                continue;
                            }
                        };
                        // Capture handler in a binding
                        // The handler is expected to be a closure that takes the event type
                        event_handlers.push(quote! {
                            .on_event(#event_name, {
                                let handler = #value;
                                move |e: Box<dyn tairitsu_vdom::EventData>| {
                                    if let Some(typed_event) = e.as_any().downcast_ref::<#event_type>() {
                                        handler(typed_event.clone());
                                    }
                                }
                            })
                        });
                        continue;
                    }
                }

                // For custom components or non-event attributes, pass as regular attribute
                let value = interpolate_expr(value);
                if name == "children" {
                    // Special handling for children - add as child, not attribute
                    children_code.push(quote! { .child(#value) });
                } else {
                    other_attrs.push(quote! { .apply_attr(#name, #value) });
                }
            }
        }
    }

    // Add element children
    for child in element.children {
        children_code.push(expand_child_method(child));
    }

    // Generate the ref attachment code if present
    let ref_code = match ref_attr {
        Some(ref_expr) => quote! { .ref_(#ref_expr.as_any_ref()) },
        None => quote! {},
    };

    quote! {
        tairitsu_vdom::VNode::Element(Box::new(
            tairitsu_vdom::VElement::new(#tag_str)
                #ref_code
                #(#other_attrs)*
                #(#event_handlers)*
                #(#children_code)*
        ))
    }
}

pub fn expand_rsx_root(root: RsxRoot) -> TokenStream2 {
    match root {
        RsxRoot::Element(elem) => expand_rsx(elem),
        RsxRoot::Fragment(children) => {
            let children_code: Vec<_> = children.into_iter().map(expand_child).collect();
            quote! {
                tairitsu_vdom::VNode::Fragment(vec![#(#children_code),*])
            }
        }
        RsxRoot::If(rsx_if) => expand_rsx_if(rsx_if),
        RsxRoot::Match(rsx_match) => expand_rsx_match(rsx_match),
        RsxRoot::For(rsx_for) => expand_rsx_for(*rsx_for),
    }
}

fn expand_rsx_if(rsx_if: RsxIf) -> TokenStream2 {
    let condition = &rsx_if.condition;
    let then_code: Vec<_> = rsx_if.then_branch.into_iter().map(expand_child).collect();
    let else_code = match rsx_if.else_branch {
        Some(RsxElse::Block(children)) => {
            let children_code: Vec<_> = children.into_iter().map(expand_child).collect();
            quote! { else { tairitsu_vdom::VNode::Fragment(vec![#(#children_code),*]) } }
        }
        Some(RsxElse::If(inner_if)) => {
            let inner_code = expand_rsx_if(*inner_if);
            quote! { else { #inner_code } }
        }
        // No `else`: nothing at all. `VNode::empty()` is an empty TEXT node:
        // it lands in the DOM as a child of its own and takes a slot in the
        // parent's `children`. An empty fragment is the renderer's "no node"
        // (see `push_flattened`), the same way Dioxus renders a false `if`.
        None => quote! { else { tairitsu_vdom::VNode::default() } },
    };
    quote! {
        if #condition {
            tairitsu_vdom::VNode::Fragment(vec![#(#then_code),*])
        } #else_code
    }
}

fn expand_rsx_match(rsx_match: RsxMatch) -> TokenStream2 {
    let scrutinee = &rsx_match.scrutinee;
    let arms_code: Vec<_> = rsx_match.arms.into_iter().map(|arm| {
        let pattern = &arm.pattern;
        let guard_code = match &arm.guard {
            Some(guard) => quote! { if #guard },
            None => quote! {},
        };
        let body_code: Vec<_> = arm.body.into_iter().map(expand_child).collect();
        quote! { #pattern #guard_code => tairitsu_vdom::VNode::Fragment(vec![#(#body_code),*]), }
    }).collect();
    quote! {
        match #scrutinee {
            #(#arms_code)*
        }
    }
}

fn expand_rsx_for(rsx_for: RsxFor) -> TokenStream2 {
    let pattern = &rsx_for.pattern;
    let iterable = &rsx_for.iterable;
    let body_code: Vec<_> = rsx_for.body.into_iter().map(expand_child).collect();
    quote! {
        {
            let mut __children = Vec::new();
            for #pattern in #iterable {
                #(__children.push(#body_code);)*
            }
            tairitsu_vdom::VNode::Fragment(__children)
        }
    }
}

fn expand_child(child: RsxChild) -> TokenStream2 {
    match child {
        RsxChild::Text(text) => {
            let text_value = text.value();
            if text_value.contains('{') && text_value.contains('}') {
                let (fmt_str, args) = parse_interp_string(&text_value);
                if !args.is_empty() {
                    let fmt_lit = LitStr::new(&fmt_str, text.span());
                    return quote! { tairitsu_vdom::VNode::Text(tairitsu_vdom::VText::new(&format!(#fmt_lit, #(#args),*))) };
                }
            }
            quote! { tairitsu_vdom::VNode::Text(tairitsu_vdom::VText::new(#text_value)) }
        }
        RsxChild::Element(elem) => expand_rsx(elem),
        RsxChild::Dynamic(expr) => {
            quote! { tairitsu_vdom::IntoVNodeChild::into_vnode_child(#expr) }
        }
        RsxChild::Spread(expr) => quote! { tairitsu_vdom::VNode::Fragment(#expr) },
        RsxChild::If(rsx_if) => expand_rsx_if(rsx_if),
        RsxChild::Match(rsx_match) => expand_rsx_match(rsx_match),
        RsxChild::For(rsx_for) => expand_rsx_for(*rsx_for),
    }
}

/// Expands a custom component (PascalCase tag) into a component function call
fn expand_custom_component(element: RsxElement) -> TokenStream2 {
    let tag = &element.tag;
    let tag_str = tag.to_string();
    let props_name = syn::Ident::new(&format!("{}Props", tag_str), tag.span());

    // Collect all props from attributes
    let mut props_fields: Vec<TokenStream2> = Vec::new();

    for attr in element.attrs {
        match attr {
            RsxAttr::Class(expr) => {
                let expr = interpolate_expr(expr);
                props_fields.push(quote! { class: #expr });
            }
            RsxAttr::Style(expr) => {
                let expr = interpolate_expr(expr);
                props_fields.push(quote! { style: #expr });
            }
            RsxAttr::Id(expr) => {
                let expr = interpolate_expr(expr);
                props_fields.push(quote! { id: #expr });
            }
            RsxAttr::Onclick(expr) => {
                // For custom components, pass onclick value directly without wrapping in EventHandler::new
                // The component's Props should define the type appropriately (Option<EventHandler<T>> or EventHandler<T>)
                props_fields.push(quote! { onclick: #expr });
            }
            RsxAttr::InnerHtml(expr) => {
                let expr = interpolate_expr(expr);
                props_fields.push(quote! { dangerous_inner_html: #expr });
            }
            RsxAttr::Ref(expr) => {
                // For custom components, pass ref_ as a prop
                props_fields.push(quote! { ref_: #expr });
            }
            RsxAttr::Key(expr) => {
                // A key on a custom component is passed through as a prop, the
                // way React hands it to the element: the component decides what
                // to do with it (typically by putting it on its root element).
                // Stringified for the same reason as above: keys are whatever
                // the author writes.
                let expr = interpolate_expr(expr);
                props_fields.push(quote! { key: (#expr).to_string() });
            }
            RsxAttr::Other { name, value } => {
                // Convert attribute name to Rust field name
                let field_name = name.as_str();
                let field_ident = syn::Ident::new(field_name, tag.span());
                let value = interpolate_expr(value);
                props_fields.push(quote! { #field_ident: #value });
            }
        }
    }

    // Handle children
    if !element.children.is_empty() {
        // Check if there's already a children field
        let has_children_field = props_fields.iter().any(|f| {
            let s = f.to_string();
            s.starts_with("children") && (s.starts_with("children :") || s.starts_with("children:"))
        });

        if !has_children_field {
            let children_code: Vec<_> = element.children.into_iter().map(expand_child).collect();
            props_fields.push(
                quote! { children: tairitsu_vdom::VNode::Fragment(vec![#(#children_code),*]) },
            );
        }
    }

    quote! {
        #tag(#props_name {
            #(#props_fields,)*
            ..Default::default()
        })
    }
}

/// Expands a child into a method call for building VElement
fn expand_child_method(child: RsxChild) -> TokenStream2 {
    match child {
        RsxChild::Text(text) => {
            let text_value = text.value();
            // Check if this is a format string like "{variable}"
            if text_value.starts_with('{')
                && text_value.ends_with('}')
                && text_value.matches('{').count() == 1
            {
                // This is a shorthand for displaying a variable: "{count}" -> count.to_string()
                let inner = &text_value[1..text_value.len() - 1];
                // Parse the inner as an expression
                if let Ok(expr) = syn::parse_str::<Expr>(inner) {
                    return quote! { .child(tairitsu_vdom::IntoVNodeChild::into_vnode_child(#expr)) };
                }
            }
            quote! { .child(tairitsu_vdom::VNode::Text(tairitsu_vdom::VText::new(#text_value))) }
        }
        RsxChild::Element(elem) => {
            let expanded = expand_rsx(elem);
            quote! { .child(#expanded) }
        }
        RsxChild::Dynamic(expr) => {
            quote! { .child(tairitsu_vdom::IntoVNodeChild::into_vnode_child(#expr)) }
        }
        RsxChild::Spread(expr) => quote! { .children(#expr) },
        RsxChild::If(rsx_if) => {
            let expanded = expand_rsx_if(rsx_if);
            quote! { .child(#expanded) }
        }
        RsxChild::Match(rsx_match) => {
            let expanded = expand_rsx_match(rsx_match);
            quote! { .child(#expanded) }
        }
        RsxChild::For(rsx_for) => {
            let expanded = expand_rsx_for(*rsx_for);
            quote! { .child(#expanded) }
        }
    }
}

fn interpolate_expr(expr: Expr) -> TokenStream2 {
    if let Expr::Lit(ExprLit {
        lit: Lit::Str(ref lit_str),
        ..
    }) = expr
    {
        let value = lit_str.value();
        if value.contains('{') && value.contains('}') {
            let (fmt_str, args) = parse_interp_string(&value);
            if !args.is_empty() {
                let fmt_lit = LitStr::new(&fmt_str, lit_str.span());
                return quote! { format!(#fmt_lit, #(#args),*) };
            }
        }
    }
    quote! { #expr }
}

fn parse_interp_string(s: &str) -> (String, Vec<TokenStream2>) {
    let mut result = String::with_capacity(s.len());
    let mut args = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'{') {
                chars.next();
                result.push_str("{{");
                continue;
            }
            let mut expr_str = String::new();
            let mut depth = 1;
            for inner_c in chars.by_ref() {
                if inner_c == '{' {
                    depth += 1;
                    expr_str.push(inner_c);
                } else if inner_c == '}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    expr_str.push(inner_c);
                } else {
                    expr_str.push(inner_c);
                }
            }
            if let Ok(expr) = syn::parse_str::<Expr>(&expr_str) {
                let idx = args.len();
                args.push(quote! { &#expr });
                result.push('{');
                result.push_str(&idx.to_string());
                result.push('}');
            } else {
                result.push('{');
                result.push_str(&expr_str);
                result.push('}');
            }
        } else if c == '}' {
            if chars.peek() == Some(&'}') {
                chars.next();
                result.push_str("}}");
            } else {
                result.push(c);
            }
        } else {
            result.push(c);
        }
    }
    (result, args)
}
