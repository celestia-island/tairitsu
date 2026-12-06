use std::ops::{Deref, DerefMut};

use tairitsu_vdom::{runtime, Classes, Signal, Style, VNode};

/// Creates a new Signal with the given initial value.
/// Takes a closure that returns the initial value (Dioxus-compatible API).
///
/// The signal automatically integrates with the reactive runtime to trigger
/// re-renders when its value changes.
///
/// Inside a component render (`with_component` / `render_component`) the signal
/// is stored in a hook slot identified by the render-scoped hook cursor: it is
/// created once and the *same* signal is handed back on every later render, so
/// its value and its re-render binding survive re-renders.
///
/// `initial` runs only on the render that creates the slot, so do not put a value
/// that must be re-evaluated on every render (viewport sizes, `Date.now()`, a
/// random number) into `initial`: it will stay at its first-render value. Read
/// such a value through a per-render computation (`use_memo` or plain code in
/// the render body) and `set` the signal explicitly when it must change.
///
/// Hooks must be called **unconditionally and in the same order on every
/// render** (React's rule of hooks): the cursor — not the call site's name —
/// is the slot identity, so a conditional or early-returned `use_signal`
/// shifts every later hook into its neighbour's slot (an old value of the
/// wrong phase, or a downcast panic when the types differ). A component must
/// likewise not render itself inside its own render — the two frames would
/// share one cursor — which `with_component` and `render_component` reject
/// (a backstop: the render driver's own in-flight latch already defers a
/// nested drain, and both guards fire while the runtime is mutably borrowed,
/// so a removed guard surfaces as a `RefCell already borrowed` panic).
///
/// Outside a component the cursor does not advance (`next_hook_index` returns
/// 0 when no component is active), so no per-render slot exists: this function
/// deliberately does not call `next_hook_index` there and keeps making a fresh
/// signal per call, exactly as before. For state that outlives a render by
/// design, use [`use_standalone_signal`].
pub fn use_signal<T: Clone + 'static, F: FnOnce() -> T>(initial: F) -> ReactiveSignal<T> {
    let Some(component_id) = runtime::active_component_id() else {
        // No active component: no hook cursor exists to name a slot, so keep
        // the historical behaviour — a fresh signal per call, nothing stored
        // (storing here would leave an entry no render can ever address).
        let signal = Signal::new(initial());
        let component_id = runtime::use_component(tairitsu_vdom::VNode::empty);
        return ReactiveSignal {
            signal,
            component_id,
        };
    };

    let key = format!("hook#{}", runtime::next_hook_index());
    let signal = runtime::hook_slot(component_id, &key, || Signal::new(initial()));

    ReactiveSignal {
        signal,
        component_id,
    }
}

pub fn use_standalone_signal<T: Clone + 'static>(initial: T) -> StandaloneSignal<T> {
    let signal = Signal::new(initial);
    let component_id =
        runtime::active_component_id().unwrap_or_else(|| runtime::use_component(VNode::empty));

    StandaloneSignal {
        signal,
        component_id,
    }
}

/// A reactive signal that automatically triggers component re-renders when modified.
#[derive(Clone)]
pub struct ReactiveSignal<T> {
    signal: Signal<T>,
    component_id: runtime::ComponentId,
}

impl<T: Clone + 'static> ReactiveSignal<T> {
    /// Get the current value of the signal.
    pub fn get(&self) -> T {
        self.signal.get()
    }

    /// Set a new value and trigger re-render.
    pub fn set(&self, value: T) {
        self.signal.set(value);
        runtime::mark_dirty(self.component_id);
    }

    /// Access the underlying signal for advanced operations.
    pub fn inner(&self) -> &Signal<T> {
        &self.signal
    }

    /// The component this signal re-renders when set.
    ///
    /// `use_signal` binds the signal to whichever component was active when it
    /// was created (`with_component`), or to a fresh empty component when none
    /// was. A consumer that creates signals outside a component — the usual
    /// pattern for app-level state passed down as props — needs this to check
    /// that the binding landed on the component whose render function it
    /// registered. A mismatch makes `set` mark a component nobody renders and
    /// the update disappears with no error.
    pub fn component_id(&self) -> runtime::ComponentId {
        self.component_id
    }

    /// Dioxus compatibility alias for get()
    pub fn read(&self) -> T {
        self.get()
    }

    /// Dioxus compatibility alias for write()
    ///
    /// Returns a guard that automatically marks the component dirty on drop,
    /// ensuring the UI re-renders after the value is mutated.
    pub fn write(&self) -> SignalWriteGuard<'_, T> {
        SignalWriteGuard::new(self.signal.write(), self.component_id)
    }
}

/// A wrapper around `RefMut` that marks the component dirty on drop.
///
/// This ensures that any mutation made through `ReactiveSignal::write()` or
/// `StandaloneSignal::write()` automatically triggers a re-render.
pub struct SignalWriteGuard<'a, T: Clone + 'static> {
    inner: std::cell::RefMut<'a, T>,
    component_id: runtime::ComponentId,
}

impl<'a, T: Clone + 'static> SignalWriteGuard<'a, T> {
    fn new(inner: std::cell::RefMut<'a, T>, component_id: runtime::ComponentId) -> Self {
        Self {
            inner,
            component_id,
        }
    }
}

impl<'a, T: Clone + 'static> Deref for SignalWriteGuard<'a, T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl<'a, T: Clone + 'static> DerefMut for SignalWriteGuard<'a, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

impl<'a, T: Clone + 'static> Drop for SignalWriteGuard<'a, T> {
    fn drop(&mut self) {
        runtime::mark_dirty_deferred(self.component_id);
    }
}

pub struct StandaloneSignal<T> {
    signal: Signal<T>,
    component_id: runtime::ComponentId,
}

impl<T: Clone + 'static> StandaloneSignal<T> {
    pub fn get(&self) -> T {
        self.signal.get()
    }

    pub fn set(&self, value: T) {
        self.signal.set(value);
        runtime::request_rerender(Some(self.component_id));
    }

    pub fn inner(&self) -> &Signal<T> {
        &self.signal
    }

    pub fn read(&self) -> T {
        self.get()
    }

    pub fn write(&self) -> SignalWriteGuard<'_, T> {
        SignalWriteGuard::new(self.signal.write(), self.component_id)
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for ReactiveSignal<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReactiveSignal")
            .field("signal", &self.signal)
            .field("component_id", &self.component_id)
            .finish()
    }
}

impl std::fmt::Display for ReactiveSignal<String> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.get())
    }
}

impl From<ReactiveSignal<String>> for Style {
    fn from(signal: ReactiveSignal<String>) -> Self {
        Style::from(signal.get())
    }
}

impl From<ReactiveSignal<String>> for Classes {
    fn from(signal: ReactiveSignal<String>) -> Self {
        Classes::from(signal.get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_use_signal() {
        let signal = use_signal(|| 0);

        assert_eq!(signal.get(), 0);

        signal.set(42);
        assert_eq!(signal.get(), 42);
    }

    #[test]
    fn test_reactive_signal_read() {
        let signal = use_signal(|| "hello");

        assert_eq!(signal.read(), "hello");
    }

    #[test]
    fn test_reactive_signal_inner() {
        let signal = use_signal(|| 123);

        // Inner signal should work independently
        let inner = signal.inner();
        assert_eq!(inner.get(), 123);
    }

    #[test]
    fn test_reactive_signal_write_marks_dirty() {
        let signal = use_signal(|| 0);

        // write() should return a guard that marks dirty on drop
        {
            let mut guard = signal.write();
            *guard = 42;
        }

        assert_eq!(signal.get(), 42);
    }

    #[test]
    fn test_standalone_signal_write_marks_dirty() {
        let signal = use_standalone_signal(0);

        {
            let mut guard = signal.write();
            *guard = 99;
        }

        assert_eq!(signal.get(), 99);
    }

    #[test]
    fn use_signal_initial_runs_only_once() {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let calls_render = std::rc::Rc::clone(&calls);

        let id = runtime::use_component(tairitsu_vdom::VNode::empty);
        // Keep the frame the first render books pending: it belongs to this
        // same `with_component` frame, and draining it here would be a render
        // of the component while that frame is still active.
        runtime::set_schedule_callback(|_booked| {});

        let rendered = runtime::with_component(id, || {
            let signal = use_signal(|| {
                calls_render.set(calls_render.get() + 1);
                calls_render.get()
            });
            signal.get()
        });

        let second = runtime::with_component(id, || {
            use_signal(|| {
                calls_render.set(calls_render.get() + 1);
                calls_render.get()
            })
            .get()
        });

        assert_eq!(
            rendered, 1,
            "the first render's `initial` provides the value"
        );
        assert_eq!(
            second, 1,
            "the second render must see the stored signal, not a new one"
        );
        assert_eq!(
            calls.get(),
            1,
            "`initial` must run only on the render that creates the slot"
        );
    }

    #[test]
    fn use_signal_persists_across_renders_of_the_same_component() {
        // The first render happens inside this `with_component` frame, so the
        // frame is still active when `set` books a render: keep the booking
        // pending and let the *second* `with_component` frame be the one that
        // runs after the booked update. (The nested frames here model a hook
        // call site, not nesting between components.)
        runtime::set_schedule_callback(|_booked| {});
        let id = runtime::use_component(tairitsu_vdom::VNode::empty);

        runtime::with_component(id, || {
            let signal = use_signal(|| 0);
            signal.set(42);
        });

        let seen = runtime::with_component(id, || use_signal(|| 0).get());

        assert_eq!(seen, 42, "the second render must get the same signal back");
    }

    #[test]
    fn two_use_signal_of_different_types_in_one_component_do_not_panic() {
        // The same hook calls twice would otherwise drain a render for the
        // same frame while it is still active; keep the booked frame pending.
        runtime::set_schedule_callback(|_booked| {});
        let id = runtime::use_component(tairitsu_vdom::VNode::empty);

        runtime::with_component(id, || {
            let count = use_signal(|| 0u32);
            let label = use_signal(String::new);

            count.set(3);
            label.set("three".to_string());

            assert_eq!(count.get(), 3);
            assert_eq!(label.get(), "three");
        });
    }

    #[test]
    fn two_use_signal_of_same_type_are_independent() {
        // The same hook calls twice would otherwise drain a render for the
        // same frame while it is still active; keep the booked frame pending.
        runtime::set_schedule_callback(|_booked| {});
        let id = runtime::use_component(tairitsu_vdom::VNode::empty);

        runtime::with_component(id, || {
            let first = use_signal(|| 1u32);
            let second = use_signal(|| 2u32);

            first.set(10);

            assert_eq!(first.get(), 10);
            assert_eq!(second.get(), 2, "second signal must not see the write");
        });
    }

    #[test]
    fn two_instances_of_the_same_component_have_independent_signals() {
        // The same hook calls twice would otherwise drain a render for the
        // same frame while it is still active; keep the booked frame pending.
        runtime::set_schedule_callback(|_booked| {});
        fn render() -> u32 {
            use_signal(|| 0u32).get()
        }

        fn render_set(value: u32) -> u32 {
            let signal = use_signal(|| 0u32);
            signal.set(value);
            signal.get()
        }

        let first = runtime::use_component(tairitsu_vdom::VNode::empty);
        let second = runtime::use_component(tairitsu_vdom::VNode::empty);

        let seen_first = runtime::with_component(first, || render_set(42));

        assert_eq!(seen_first, 42, "first instance keeps its own signal");

        let seen_second = runtime::with_component(second, render);
        assert_eq!(seen_second, 0, "second instance must not read the first's");
    }
}
