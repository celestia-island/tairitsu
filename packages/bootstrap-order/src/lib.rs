//! Gate: the bootstrap order the guides teach must be the order the example runs.
//!
//! Issue #217. The documented order was render-first, register-the-component
//! after. In that order the first frame runs with NO active component, so every
//! hook signal it creates binds to a throwaway component; a later set then marks
//! a component nothing renders, and the update disappears with no error. The
//! order that works is:
//!
//!   use_component(render)                    register the component
//!   with_component(component_id, render)     the first frame INSIDE it
//!   init_runtime(root)                       scheduler + patch applier
//!   store_initial_vnode(component_id, vnode) the baseline the first update diffs
//!
//! # Why this is a parser and not a pile of regexes
//!
//! Six review rounds measured the hand-written direction failing: every fix
//! introduced the next lexical hole (a brace inside a string, a nested block
//! comment, two definitions on one line, the angle of an arrow). The ruling was
//! to stop hand-writing lexers and use pest with ONE language-neutral token
//! vocabulary, so a TypeScript grammar can later plug into the same state
//! machine instead of starting a new parser family.
//!
//! # Layers
//!
//! * rust_lex.pest - lexical only: a fixed token vocabulary, no AST.
//! * lex - runs the grammar, yields tokens with byte spans and line numbers.
//! * structure - the finite state machine: where a fn definition is (with a
//!   body, not a trait declaration), where its braces close, and which item an
//!   attribute block belongs to.
//! * gate - the contract: the example's order, the entry point's shape, and
//!   every documentation page that shows the order.
//! * wiring - the justfile half: just's own JSON dump is parsed, so no
//!   justfile text is ever scanned by hand.

pub mod gate;
pub mod lex;
pub mod selftest;
pub mod structure;
pub mod wiring;

pub use gate::{check, entry_facts, order_of, render_sequence, EntryFacts, Report};
pub use lex::{tokenize, Span, Token, TokenKind};
pub use selftest::{selftest, EXPECTED_SELFTEST_ASSERTIONS};
pub use structure::{
    attributes_of_item, fn_definitions, fn_items, fn_signature_at, is_cfg_attribute, Definition,
    FnSignature, ItemShape,
};
