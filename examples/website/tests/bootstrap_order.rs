//! The bootstrap order from issue #217, pinned behaviourally.
//!
//! `bootstrap::boot_app` is the order the guides teach. These tests drive it
//! with a recording host (no DOM) and assert what the order buys: the first
//! frame's signals belong to the app's component, a later `set` reaches the
//! host as an update, and the first frame renders exactly once.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use tairitsu_hooks::{use_signal, ReactiveSignal};
use tairitsu_vdom::{
    runtime::{self, ComponentId},
    Patch, VElement, VNode, VText,
};
use tairitsu_website::bootstrap::{boot_app, BootstrapHost};

thread_local! {
    /// What a first frame hands the app: the signal `App.count` would hold.
    static FIRST_FRAME_SIGNAL: RefCell<Option<ReactiveSignal<i32>>> = const { RefCell::new(None) };
    /// How many times the app's render function has run.
    static RENDERS: Cell<u32> = const { Cell::new(0) };
}

/// The app's render function: it creates a hook signal during the frame, which
/// is what makes the bootstrap order observable.
fn app_render() -> VNode {
    RENDERS.with(|c| c.set(c.get() + 1));
    let count = use_signal(|| 0i32);
    FIRST_FRAME_SIGNAL.with(|slot| *slot.borrow_mut() = Some(count.clone()));
    let value = count.get();
    VNode::Element(Box::new(
        VElement::new("div").child(VNode::Text(VText::new(&format!("count={value}")))),
    ))
}

#[derive(Clone, Default)]
struct Recorder {
    mounts: Rc<Cell<u32>>,
    inits: Rc<Cell<u32>>,
    mounted: Rc<RefCell<Vec<VNode>>>,
    batches: Rc<RefCell<Vec<(ComponentId, Vec<Patch>)>>>,
    frames: Rc<RefCell<Vec<Box<dyn FnOnce()>>>>,
}

impl Recorder {
    fn new() -> Self {
        Self::default()
    }

    /// Stand in for the embedder's scheduler and patch applier.
    fn install(&self) {
        let frames = Rc::clone(&self.frames);
        runtime::set_schedule_callback(move |frame| frames.borrow_mut().push(frame));
        let batches = Rc::clone(&self.batches);
        runtime::set_apply_patches_callback(move |id, patches| {
            batches.borrow_mut().push((id, patches));
        });
    }

    /// Run every booked frame — what a real host does on the next animation tick.
    fn deliver_frames(&self) {
        loop {
            let next = {
                let mut booked = self.frames.borrow_mut();
                if booked.is_empty() {
                    None
                } else {
                    Some(booked.remove(0))
                }
            };
            match next {
                Some(frame) => frame(),
                None => break,
            }
        }
    }

    fn batches(&self) -> Vec<(ComponentId, Vec<Patch>)> {
        self.batches.borrow().clone()
    }
}

impl BootstrapHost for Recorder {
    fn mount_first_frame(&mut self, vnode: VNode) -> anyhow::Result<u64> {
        self.mounts.set(self.mounts.get() + 1);
        self.mounted.borrow_mut().push(vnode);
        Ok(7)
    }

    fn init_runtime(&mut self, _root_element: u64) {
        self.inits.set(self.inits.get() + 1);
    }
}

/// Every text an update wrote, including texts nested under `UpdateChild`
/// (a patch batch addresses the root and nests the child-level edits).
fn updated_texts(patches: &[Patch]) -> Vec<String> {
    let mut texts = Vec::new();
    for patch in patches {
        match patch {
            Patch::UpdateText { text } => texts.push(text.clone()),
            Patch::UpdateChild { patches, .. } => texts.extend(updated_texts(patches)),
            _ => {}
        }
    }
    texts
}

fn first_frame_signal() -> ReactiveSignal<i32> {
    FIRST_FRAME_SIGNAL.with(|slot| {
        slot.borrow()
            .clone()
            .expect("the first frame must have created its signal")
    })
}

/// A `set` on a signal the first frame created must reach the host as an
/// update of the app's component.
///
/// MUT:bootstrap-first-frame-update — moving the first frame out of
/// `with_component` (or leaving it where the old docs put it, before
/// `use_component`) binds the signal to a throwaway component; `set` then
/// renders that throwaway one and this assertion sees no batch for the app.
#[test]
fn a_set_on_a_first_frame_signal_reaches_the_host() {
    let mut host = Recorder::new();
    host.install();
    let booted = boot_app(&mut host, app_render).expect("boot");
    let count = first_frame_signal();
    assert_eq!(
        count.component_id(),
        booted.component_id,
        "a first-frame signal must belong to the app's component"
    );

    count.set(5);
    host.deliver_frames();

    let batches = host.batches();
    assert!(
        !batches.is_empty(),
        "the update never reached the host: set() marked a component nothing renders"
    );
    assert!(
        batches.iter().all(|(id, _)| *id == booted.component_id),
        "the batch must be addressed to the app's component"
    );

    // An UpdateText (not a CreateNode) proves the stored baseline is the vnode
    // the host mounted: diffing against nothing re-creates the whole tree.
    let texts: Vec<String> = batches
        .iter()
        .flat_map(|(_, patches)| updated_texts(patches))
        .collect();
    assert!(
        texts.contains(&"count=5".to_string()),
        "expected an UpdateText(\"count=5\") patch, got {texts:?} in {batches:?}"
    );
}

/// The first frame runs exactly once and is mounted exactly once.
///
/// MUT:bootstrap-duplicate-render — the order the old docs showed rendered the
/// app twice (once for the mount, once for the component); the second render
/// is a vnode the host never shows, so a first-frame `set` diffs against a
/// tree that is not on screen.
#[test]
fn the_first_frame_renders_once_and_mounts_once() {
    let mut host = Recorder::new();
    host.install();
    let booted = boot_app(&mut host, app_render).expect("boot");

    assert_eq!(
        RENDERS.with(|c| c.get()),
        1,
        "the first frame must run once, not once per bootstrap step"
    );
    assert_eq!(host.mounts.get(), 1, "exactly one mount");
    assert_eq!(host.inits.get(), 1, "exactly one runtime init");
    assert_eq!(
        host.mounted.borrow().len(),
        1,
        "the host is handed exactly one vnode"
    );
    assert_eq!(
        booted.vnode.render_to_html(),
        host.mounted.borrow()[0].render_to_html(),
        "the stored baseline must be the vnode the host mounted"
    );
}

/// The entry point must actually run the bootstrap.
///
/// The STRUCTURAL lock (does `run_app` call `boot_app`, exactly one definition,
/// no cfg twin, no re-inlined step) lives in `packages/bootstrap-order` (the
/// `bootstrap-order` gate) only. It used to be mirrored here by a second
/// hand-written Rust lexer, and the two drifted: the Rust side counted raw
/// substrings (so `fn boot_app_extra` matched) and its brace walk did not read
/// generics, which meant a gate-only regression could never be caught by
/// `cargo test` and a Rust-only one could.
/// One implementation, in the gate.
///
/// What stays here is what only running the example can show: the call path is
/// live. `boot_app` registers the app's component, so the registry must grow —
/// a call moved into a `#[cfg(test)]` block is compiled out of this build and
/// leaves the registry unchanged.
///
/// MUT:bootstrap-entry-observable — moving the only boot_app call into a
/// `#[cfg(test)]` block reds this assertion with before 0 / after 0.
#[test]
fn the_entry_point_runs_boot_app() {
    // vdom exposes the registry count only positionally, as the FOURTH slot of
    // debug_state() -> (scheduled, flushing, dirty, components). A reorder there
    // needs the same reorder here; the assertion is a delta rather than an
    // absolute count so an app that grows child components keeps this green.
    let (_, _, _, components_before) = runtime::debug_state();
    tairitsu_website::run_app().expect("run_app must succeed on the native host");
    let (_, _, _, components_after) = runtime::debug_state();
    assert!(
        components_after > components_before,
        "run_app must actually register the app's component (before {components_before}, after {components_after})"
    );
}

/// A second update lands too — the bootstrap leaves a live component, not a
/// one-shot render that happens to answer the first write.
#[test]
fn later_updates_keep_landing() {
    let mut host = Recorder::new();
    host.install();
    let booted = boot_app(&mut host, app_render).expect("boot");
    let count = first_frame_signal();

    count.set(1);
    host.deliver_frames();
    count.set(2);
    host.deliver_frames();

    let texts: Vec<String> = host
        .batches()
        .iter()
        .filter(|(id, _)| *id == booted.component_id)
        .flat_map(|(_, patches)| updated_texts(patches))
        .collect();
    assert_eq!(texts, vec!["count=1".to_string(), "count=2".to_string()]);
}
