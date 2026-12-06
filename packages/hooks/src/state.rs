use std::{cell::RefCell, rc::Rc};

use tairitsu_vdom::{runtime, VNode};

pub struct StateSetter<T> {
    inner: Rc<RefCell<T>>,
    component_id: usize,
}

impl<T> StateSetter<T> {
    pub fn set(&self, value: T) {
        *self.inner.borrow_mut() = value;
        runtime::mark_dirty_deferred(self.component_id);
    }
}

impl<T> std::fmt::Debug for StateSetter<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateSetter")
            .field("component_id", &self.component_id)
            .finish()
    }
}

/// Declare a piece of component state, kept for the component's lifetime.
///
/// Inside a component render (`with_component` / `render_component`) the state
/// lives in a hook slot identified by the render-scoped hook cursor, so two
/// `use_state` calls in one component get two independent cells, each keeping
/// its value across re-renders.
///
/// `initial` runs only on the render that creates the slot. Do not put a value
/// that must be re-evaluated every render (viewport sizes, `Date.now()`, a
/// random number) into `initial`: it stays at its first-render value. Read such
/// a value through a per-render computation (`use_memo` or plain code in the
/// render body) and `set` the state explicitly when it has to change.
///
/// Hooks must be called **unconditionally and in the same order on every
/// render** (React's rule of hooks): the cursor — not the call site's name —
/// is the slot identity, so a conditional or early-returned `use_state` shifts
/// every later hook into its neighbour's slot (wrong values, or a downcast
/// panic when the types differ). A component must likewise not render itself
/// inside its own render — both frames would share one cursor, same-typed
/// states would silently alias and differently-typed ones would panic on the
/// slot downcast — which `with_component` / `render_component` reject up front.
///
/// Outside a component the cursor does not advance (`next_hook_index` returns 0
/// when no component is active), so no per-render slot exists: this function
/// deliberately does not call `next_hook_index` there and keeps the single
/// fixed slot on a fresh empty component, as before.
pub fn use_state<T: Clone + Default + 'static>(initial: T) -> (Rc<RefCell<T>>, StateSetter<T>) {
    let Some(component_id) = runtime::active_component_id() else {
        // No active component: keep the historical path byte for byte — a
        // fresh empty component and the one fixed slot every call shares.
        let component_id = runtime::use_component(VNode::empty);
        let state =
            runtime::hook_slot(component_id, "use_state", || Rc::new(RefCell::new(initial)));
        return (
            Rc::clone(&state),
            StateSetter {
                inner: state,
                component_id,
            },
        );
    };

    let key = format!("hook#{}", runtime::next_hook_index());
    let state = runtime::hook_slot(component_id, &key, || Rc::new(RefCell::new(initial)));
    let setter = StateSetter {
        inner: Rc::clone(&state),
        component_id,
    };

    (state, setter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_use_state() {
        let (state, set_state) = use_state(0);

        assert_eq!(*state.borrow(), 0);

        set_state.set(42);
        assert_eq!(*state.borrow(), 42);
    }

    #[test]
    fn test_use_state_marks_dirty() {
        let (_state, set_state) = use_state(0);

        runtime::flush_render();

        set_state.set(42);
        assert_eq!(*_state.borrow(), 42);
    }

    #[test]
    fn two_use_state_of_different_types_in_one_component_do_not_panic() {
        let id = runtime::use_component(VNode::empty);

        // Before the cursor, both calls shared the literal key "use_state",
        // so the second `hook_slot` downcast into the first one's type and
        // panicked.
        runtime::with_component(id, || {
            let (count, set_count) = use_state(0u32);
            let (label, set_label) = use_state(String::new());

            set_count.set(7);
            set_label.set("seven".to_string());

            assert_eq!(*count.borrow(), 7);
            assert_eq!(*label.borrow(), "seven".to_string());
        });
    }

    #[test]
    fn two_use_state_of_same_type_are_independent() {
        let id = runtime::use_component(VNode::empty);

        runtime::with_component(id, || {
            let (first, set_first) = use_state(1u32);
            let (second, set_second) = use_state(2u32);

            assert_eq!(*first.borrow(), 1);
            assert_eq!(*second.borrow(), 2);

            // With one shared slot these two handles alias the same cell.
            set_first.set(10);
            assert_eq!(*first.borrow(), 10);
            assert_eq!(*second.borrow(), 2, "second cell must not see the write");

            set_second.set(20);
            assert_eq!(*first.borrow(), 10);
            assert_eq!(*second.borrow(), 20);
        });
    }

    #[test]
    fn use_state_keeps_its_slot_across_renders_of_the_same_component() {
        let id = runtime::use_component(VNode::empty);

        runtime::with_component(id, || {
            let (value, setter) = use_state(0u32);
            assert_eq!(*value.borrow(), 0, "first render starts from `initial`");
            setter.set(1);
            assert_eq!(
                *value.borrow(),
                1,
                "the setter and the handle must share one cell"
            );
        });

        let seen = runtime::with_component(id, || *use_state(0u32).0.borrow());

        assert_eq!(seen, 1, "second render must read the slot's current value");
    }

    #[test]
    fn two_instances_of_the_same_render_fn_have_independent_hook_slots() {
        fn render() -> u32 {
            *use_state(0u32).0.borrow()
        }

        let first = runtime::use_component(VNode::empty);
        let second = runtime::use_component(VNode::empty);

        runtime::with_component(first, || {
            let (_value, setter) = use_state(0u32);
            setter.set(42);
        });

        let seen_first = runtime::with_component(first, render);
        let seen_second = runtime::with_component(second, render);

        assert_eq!(seen_first, 42, "first instance keeps its own slot");
        assert_eq!(seen_second, 0, "second instance must not read the first's");
    }
}
