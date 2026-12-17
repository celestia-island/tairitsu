//! Memoization for the DOM patch walk (issue #214 / D4).
//!
//! A text update over a 1000-row list re-walked the DOM child list for every
//! row: `node.getChildNodes` + `node-list.item` per lookup and a
//! `node.getNodeType` per patch (8124 WIT glue calls for one click, measured).
//! This module holds the memo the patch path in `wit_platform::wasm_impl`
//! consults; it is pure so the invalidation rules can be unit-tested on the
//! host.
//!
//! # What is cached, and why it is safe
//!
//! Three things, each with a different lifetime:
//!
//! * **Node type per handle** (element / text / …) — the DOM never changes a
//!   node's `nodeType`, and browser-glue's `__storeNode` / `__storeElement`
//!   return the same handle for the same DOM node for the lifetime of the
//!   instance (`__nodeIdentity` in `helpers.ts`). Safe across flushes.
//! * **Child-list handle per parent** — the `childNodes` a host hands out is
//!   a live NodeList; its `.length` / `.item()` read the current DOM. The
//!   handle only names that list, so it is safe across flushes too. Keeping
//!   it also stops the guest from minting a fresh NodeList handle on every
//!   lookup.
//! * **Child at (parent, index) and the child count** — valid only until the
//!   parent's child list changes. Every guest-side structural mutation
//!   (`appendChild`, `insertBefore`, `removeChild`, `replaceChild`,
//!   `setTextContent` / `innerHTML` on an element) reports through the
//!   `note_*` methods below, which shift or drop the cached entries. The
//!   per-flush entries are also dropped at the start of every top-level patch
//!   batch (`begin_flush`), so a child-list change made by host JavaScript
//!   outside the guest — the one mutation the guest cannot see — can only
//!   affect the current batch, never the next one.
//!
//! Child handles themselves stay valid (handle identity is per DOM node), so
//! `node_types` and the child-list handles are deliberately NOT cleared by
//! `begin_flush`; only `clear()` (navigation / `WitPlatform::clear_cache`)
//! drops them.
//!
//! # The one shape the `note_*` methods do not model: a move
//!
//! `appendChild` / `insertBefore` of a node that already has a parent MOVES
//! it: the old slot is vacated and the old parent's cache is not told. The
//! memo's `note_append` / `note_insert` / `note_child_inserted_before` record
//! the child as if it were new, so after a move the OLD parent's per-flush
//! lookups — its cached length included, on a cross-parent move as much as a
//! same-parent one — can be one off until the next `begin_flush`. The patch walk never moves: it only appends/inserts
//! freshly created nodes. Moves reach the memo through the public
//! `WitPlatform::append_child` / `insert_before` and the event-handler
//! `append_child`, so a read through the memoized `DomOps::first_child`
//! between such a move and the next flush can see the stale per-flush entries;
//! nothing in the tree does that today. Keeping the old parent's bookkeeping
//! exact would require a parent lookup per mutation (one more glue call),
//! which is not worth a path no caller takes.

use std::collections::HashMap;

/// Cached view of one parent's child list.
#[derive(Debug, Default)]
struct ChildCache {
    /// Handle of the host `childNodes` NodeList (a live view of the list).
    list: Option<u64>,
    /// Child count, when the current flush asked for it.
    len: Option<usize>,
    /// Index -> child handle. `Some(None)` records a host answer of "no node
    /// at this index"; `None` means that index was never asked.
    items: HashMap<usize, Option<u64>>,
}

impl ChildCache {
    /// Drop the per-flush lookups, keeping the live list handle.
    fn begin_flush(&mut self) {
        self.len = None;
        self.items.clear();
    }

    /// Drop the lookups that depend on the current child list, keeping the
    /// live list handle.
    fn drop_children(&mut self) {
        self.len = None;
        self.items.clear();
    }

    fn find_child(&self, child: u64) -> Option<usize> {
        self.items
            .iter()
            .find_map(|(&index, &value)| (value == Some(child)).then_some(index))
    }

    /// Shift every cached entry at `>= index` up by one and record `child` at
    /// `index`.
    fn shift_up(&mut self, index: usize) {
        let mut shifted = HashMap::with_capacity(self.items.len() + 1);
        for (key, value) in self.items.drain() {
            let key = if key >= index { key + 1 } else { key };
            shifted.insert(key, value);
        }
        self.items = shifted;
    }

    /// Shift every cached entry at `> index` down by one.
    fn shift_down(&mut self, index: usize) {
        let mut shifted = HashMap::with_capacity(self.items.len());
        for (key, value) in self.items.drain() {
            if key == index {
                continue;
            }
            let key = if key > index { key - 1 } else { key };
            shifted.insert(key, value);
        }
        self.items = shifted;
    }
}

/// Memo for the patch walk. See the module docs for what each cache relies
/// on for correctness.
#[derive(Debug, Default)]
pub struct PatchMemo {
    children: HashMap<u64, ChildCache>,
    node_types: HashMap<u64, u16>,
}

impl PatchMemo {
    /// Create an empty memo.
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop everything, including the handle-keyed entries. Call when the
    /// DOM relationship may have changed wholesale (navigation / a full
    /// cache clear).
    pub fn clear(&mut self) {
        self.children.clear();
        self.node_types.clear();
    }

    /// Start a top-level patch batch: drop the per-flush child lookups and
    /// lengths, keep the handle-keyed entries (node types, list handles).
    pub fn begin_flush(&mut self) {
        for cache in self.children.values_mut() {
            cache.begin_flush();
        }
    }

    /// Cached node type for `handle`.
    pub fn cached_node_type(&self, handle: u64) -> Option<u16> {
        self.node_types.get(&handle).copied()
    }

    /// Record the node type of `handle`.
    pub fn store_node_type(&mut self, handle: u64, node_type: u16) {
        self.node_types.insert(handle, node_type);
    }

    /// Cached child-list handle for `parent`.
    pub fn cached_child_list(&self, parent: u64) -> Option<u64> {
        self.children.get(&parent).and_then(|cache| cache.list)
    }

    /// Record the child-list handle of `parent`.
    pub fn store_child_list(&mut self, parent: u64, list: u64) {
        self.children.entry(parent).or_default().list = Some(list);
    }

    /// Cached child count for `parent` in this flush.
    pub fn cached_child_count(&self, parent: u64) -> Option<usize> {
        self.children.get(&parent).and_then(|cache| cache.len)
    }

    /// Record the child count of `parent` for this flush.
    pub fn store_child_count(&mut self, parent: u64, len: usize) {
        self.children.entry(parent).or_default().len = Some(len);
    }

    /// Cached answer for the child at `(parent, index)`. `None` = not asked in
    /// this flush; `Some(None)` = asked and there is no node at that index.
    pub fn cached_child_at(&self, parent: u64, index: usize) -> Option<Option<u64>> {
        self.children
            .get(&parent)
            .and_then(|cache| cache.items.get(&index).copied())
    }

    /// Record the child at `(parent, index)` for this flush.
    pub fn store_child_at(&mut self, parent: u64, index: usize, child: Option<u64>) {
        self.children
            .entry(parent)
            .or_default()
            .items
            .insert(index, child);
    }

    /// The parent's child list was replaced wholesale (`setTextContent` or
    /// `innerHTML` on an element, a reconcile clear): drop its lookups.
    pub fn note_children_replaced(&mut self, parent: u64) {
        if let Some(cache) = self.children.get_mut(&parent) {
            cache.drop_children();
        }
    }

    /// `child` was appended to `parent` (end of the list). Assumes a NEW
    /// node: a node moved from another parent leaves that parent's entries
    /// stale (see the module doc, "The one shape the note_* methods do not
    /// model").
    pub fn note_append(&mut self, parent: u64, child: u64) {
        let Some(cache) = self.children.get_mut(&parent) else {
            return;
        };
        match cache.len {
            Some(len) => {
                cache.items.insert(len, Some(child));
                cache.len = Some(len + 1);
            }
            None => {
                // The end is unknown, so no cached index can be placed.
                cache.items.clear();
            }
        }
    }

    /// `child` was inserted at `index` in `parent`'s child list. Assumes a
    /// NEW node (same move caveat as `note_append`).
    pub fn note_insert(&mut self, parent: u64, index: usize, child: u64) {
        let Some(cache) = self.children.get_mut(&parent) else {
            return;
        };
        cache.shift_up(index);
        cache.items.insert(index, Some(child));
        if let Some(len) = cache.len {
            cache.len = Some(len + 1);
        }
    }

    /// The child at `index` was removed from `parent`'s child list.
    pub fn note_remove(&mut self, parent: u64, index: usize) {
        let Some(cache) = self.children.get_mut(&parent) else {
            return;
        };
        cache.shift_down(index);
        if let Some(len) = cache.len {
            cache.len = Some(len.saturating_sub(1));
        }
    }

    /// `child` was removed from `parent` (handle known, index not). Shifts the
    /// cached entries when the child's index is known, drops them otherwise.
    pub fn note_child_removed(&mut self, parent: u64, child: u64) {
        let Some(cache) = self.children.get_mut(&parent) else {
            return;
        };
        match cache.find_child(child) {
            Some(index) => {
                cache.shift_down(index);
                if let Some(len) = cache.len {
                    cache.len = Some(len.saturating_sub(1));
                }
            }
            None => {
                cache.items.clear();
                if let Some(len) = cache.len {
                    cache.len = Some(len.saturating_sub(1));
                }
            }
        }
    }

    /// `new` replaced `old` in `parent`'s child list (same index, same count).
    pub fn note_child_replaced(&mut self, parent: u64, old: u64, new: u64) {
        let Some(cache) = self.children.get_mut(&parent) else {
            return;
        };
        if let Some(index) = cache.find_child(old) {
            cache.items.insert(index, Some(new));
        }
    }

    /// `child` was inserted before `reference` in `parent`'s child list.
    /// Assumes a NEW node (same move caveat as `note_append`).
    pub fn note_child_inserted_before(&mut self, parent: u64, reference: u64, child: u64) {
        let Some(index) = self
            .children
            .get(&parent)
            .and_then(|cache| cache.find_child(reference))
        else {
            // The reference's index is unknown: any cached index after it may
            // now be off by one.
            if let Some(cache) = self.children.get_mut(&parent) {
                cache.drop_children();
            }
            return;
        };
        self.note_insert(parent, index, child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake DOM: parent -> child handles, with the host-call counters the
    /// memo is meant to remove.
    struct FakeDom {
        children: HashMap<u64, Vec<u64>>,
        node_types: HashMap<u64, u16>,
        list_handles: HashMap<u64, u64>,
        next_list: u64,
        node_type_calls: usize,
        child_nodes_calls: usize,
        length_calls: usize,
        item_calls: usize,
    }

    impl FakeDom {
        fn new() -> Self {
            Self {
                children: HashMap::new(),
                node_types: HashMap::new(),
                list_handles: HashMap::new(),
                next_list: 1,
                node_type_calls: 0,
                child_nodes_calls: 0,
                length_calls: 0,
                item_calls: 0,
            }
        }

        fn set_children(&mut self, parent: u64, children: Vec<u64>) {
            for &child in &children {
                self.node_types.insert(child, 1);
            }
            self.children.insert(parent, children);
            self.node_types.insert(parent, 1);
        }

        fn node_type(&mut self, memo: &mut PatchMemo, handle: u64) -> u16 {
            if let Some(t) = memo.cached_node_type(handle) {
                return t;
            }
            self.node_type_calls += 1;
            let t = *self.node_types.get(&handle).unwrap_or(&3);
            memo.store_node_type(handle, t);
            t
        }

        fn child_list(&mut self, memo: &mut PatchMemo, parent: u64) -> u64 {
            if let Some(list) = memo.cached_child_list(parent) {
                return list;
            }
            self.child_nodes_calls += 1;
            let list = *self.list_handles.entry(parent).or_insert_with(|| {
                let list = self.next_list;
                self.next_list += 1;
                list
            });
            memo.store_child_list(parent, list);
            list
        }

        fn child_count(&mut self, memo: &mut PatchMemo, parent: u64) -> usize {
            if let Some(len) = memo.cached_child_count(parent) {
                return len;
            }
            let _list = self.child_list(memo, parent);
            self.length_calls += 1;
            let len = self.children.get(&parent).map_or(0, Vec::len);
            memo.store_child_count(parent, len);
            len
        }

        fn child_at(&mut self, memo: &mut PatchMemo, parent: u64, index: usize) -> Option<u64> {
            if let Some(hit) = memo.cached_child_at(parent, index) {
                return hit;
            }
            if memo
                .cached_child_count(parent)
                .is_some_and(|len| index >= len)
            {
                return None;
            }
            let _list = self.child_list(memo, parent);
            self.item_calls += 1;
            let child = self
                .children
                .get(&parent)
                .and_then(|c| c.get(index))
                .copied();
            memo.store_child_at(parent, index, child);
            child
        }

        // Host mutations, each mirroring the invalidation the guest reports.
        fn append(&mut self, memo: &mut PatchMemo, parent: u64, child: u64) {
            self.children.entry(parent).or_default().push(child);
            memo.note_append(parent, child);
        }

        fn insert(&mut self, memo: &mut PatchMemo, parent: u64, index: usize, child: u64) {
            self.children
                .entry(parent)
                .or_default()
                .insert(index, child);
            memo.note_insert(parent, index, child);
        }

        fn remove(&mut self, memo: &mut PatchMemo, parent: u64, index: usize) -> Option<u64> {
            let list = self.children.entry(parent).or_default();
            let removed = if index < list.len() {
                Some(list.remove(index))
            } else {
                None
            };
            memo.note_remove(parent, index);
            removed
        }

        /// `removeChild(child)`: the host removes the node wherever it is in the
        /// parent's list; the guest only knows the handle, never the index.
        fn remove_child(&mut self, memo: &mut PatchMemo, parent: u64, child: u64) -> bool {
            let removed = self.children.get_mut(&parent).is_some_and(|list| {
                match list.iter().position(|&c| c == child) {
                    Some(index) => {
                        list.remove(index);
                        true
                    }
                    None => false,
                }
            });
            if removed {
                memo.note_child_removed(parent, child);
            }
            removed
        }

        fn replace(&mut self, memo: &mut PatchMemo, parent: u64, index: usize, child: u64) {
            let list = self.children.entry(parent).or_default();
            if index < list.len() {
                let old = list[index];
                list[index] = child;
                memo.note_child_replaced(parent, old, child);
            }
        }

        fn set_text(&mut self, memo: &mut PatchMemo, parent: u64, text: u64) {
            self.children.insert(parent, vec![text]);
            memo.note_children_replaced(parent);
        }
    }

    #[test]
    fn node_type_is_cached_across_flushes() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11]);
        assert_eq!(dom.node_type(&mut memo, 10), 1);
        assert_eq!(dom.node_type(&mut memo, 10), 1);
        memo.begin_flush();
        assert_eq!(dom.node_type(&mut memo, 10), 1);
        assert_eq!(
            dom.node_type_calls, 1,
            "node type is immutable, cached for the handle"
        );
        memo.clear();
        assert_eq!(dom.node_type(&mut memo, 10), 1);
        assert_eq!(dom.node_type_calls, 2, "clear drops the handle-keyed cache");
    }

    #[test]
    fn child_at_hits_within_one_flush_and_misses_after_begin_flush() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11, 12]);
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(11));
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(11));
        assert_eq!((dom.child_nodes_calls, dom.item_calls), (1, 1));
        assert_eq!(dom.child_at(&mut memo, 1, 2), Some(12));
        assert_eq!(dom.child_at(&mut memo, 1, 2), Some(12));
        assert_eq!((dom.child_nodes_calls, dom.item_calls), (1, 2));
        // Past the end is cached as "no child" too.
        assert_eq!(dom.child_at(&mut memo, 1, 9), None);
        assert_eq!(dom.child_at(&mut memo, 1, 9), None);
        assert_eq!(dom.item_calls, 3);
        // Next flush re-reads the list (host JavaScript may have changed it),
        // but the live list handle is kept.
        memo.begin_flush();
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(11));
        assert_eq!(dom.item_calls, 4);
        assert_eq!(dom.child_nodes_calls, 1, "list handle survives the flush");
    }

    #[test]
    fn child_count_is_cached_and_survives_an_append() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11]);
        assert_eq!(dom.child_count(&mut memo, 1), 2);
        assert_eq!(dom.child_count(&mut memo, 1), 2);
        assert_eq!(dom.length_calls, 1);
        dom.append(&mut memo, 1, 12);
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        assert_eq!(dom.length_calls, 1, "append updates the cached length");
        assert_eq!(dom.child_at(&mut memo, 1, 2), Some(12));
        assert_eq!(dom.item_calls, 0, "append records the new child at the end");
        memo.begin_flush();
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        assert_eq!(dom.length_calls, 2);
    }

    #[test]
    fn insert_shifts_cached_indices_up() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11, 12]);
        // Warm the cache for every index and the length.
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        for i in 0..3 {
            dom.child_at(&mut memo, 1, i);
        }
        dom.insert(&mut memo, 1, 1, 99);
        assert_eq!(dom.child_count(&mut memo, 1), 4);
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(10));
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(99));
        assert_eq!(
            dom.child_at(&mut memo, 1, 2),
            Some(11),
            "old index 1 moved to 2"
        );
        assert_eq!(
            dom.child_at(&mut memo, 1, 3),
            Some(12),
            "old index 2 moved to 3"
        );
        assert_eq!(
            (dom.child_nodes_calls, dom.length_calls, dom.item_calls),
            (1, 1, 3),
            "shifted lookups reuse the memo instead of re-reading the list"
        );
    }

    #[test]
    fn remove_shifts_cached_indices_down() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11, 12]);
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        for i in 0..3 {
            dom.child_at(&mut memo, 1, i);
        }
        // Descending-index removal, the order the patch walk uses when it
        // defers removals: index 2 first, then index 1.
        assert_eq!(dom.remove(&mut memo, 1, 2), Some(12));
        assert_eq!(dom.child_count(&mut memo, 1), 2);
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(11));
        assert_eq!(dom.remove(&mut memo, 1, 1), Some(11));
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(10));
        assert_eq!(dom.child_at(&mut memo, 1, 1), None);
        assert_eq!(dom.child_count(&mut memo, 1), 1);
        assert_eq!(
            (dom.child_nodes_calls, dom.length_calls, dom.item_calls),
            (1, 1, 3),
            "the recorded length answers the past-the-end probe"
        );
    }

    /// `removeChild` reports a HANDLE, not an index: `note_child_removed` has
    /// to find the child itself. A no-op body here would leave the cached
    /// length and slots one too many — the round-1 mutation review found the
    /// suite green with exactly that mutation, because this test used to call
    /// the index form. MUT:remove-by-handle-known-index
    #[test]
    fn remove_by_handle_shifts_cached_indices_when_the_child_is_known() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11, 12]);
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        // Warm every slot so the shift is observable without a fetch.
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(10));
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(11));
        assert_eq!(dom.child_at(&mut memo, 1, 2), Some(12));
        assert_eq!(dom.item_calls, 3);
        assert!(dom.remove_child(&mut memo, 1, 11));
        assert_eq!(dom.child_count(&mut memo, 1), 2);
        // The slot BEFORE the removed one must not move: a shift that starts
        // one slot early leaves 11 here while the DOM has 10 (round-2 review).
        assert_eq!(
            dom.child_at(&mut memo, 1, 0),
            Some(10),
            "index 0 is untouched by removing index 1"
        );
        assert_eq!(
            dom.child_at(&mut memo, 1, 1),
            Some(12),
            "index 1 must now name the old index 2"
        );
        assert_eq!(
            dom.child_at(&mut memo, 1, 2),
            None,
            "the old last index is past the end"
        );
        assert_eq!(dom.item_calls, 3, "all four answers came from the memo");
    }

    /// A handle the memo has never placed (the slot was not warmed, or the
    /// child came from somewhere the guest did not record): the lookups are
    /// dropped rather than guessed, the length still shrinks, and a fresh
    /// fetch answers the live DOM. MUT:remove-by-handle-unknown-index
    #[test]
    fn remove_by_handle_drops_unknown_indices_but_keeps_the_length() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11, 12]);
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        // Warm index 1 only: removing 10 (index 0) is not findable by handle.
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(11));
        assert!(dom.remove_child(&mut memo, 1, 10));
        assert_eq!(dom.child_count(&mut memo, 1), 2);
        // The warmed slot is dropped, so index 1 is fetched fresh and names 12.
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(12));
        assert_eq!(dom.item_calls, 2);
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(11));
        assert_eq!(dom.child_at(&mut memo, 1, 2), None);
        assert_eq!(
            dom.item_calls, 3,
            "the past-end answer is the memo's, not a fetch"
        );
    }

    #[test]
    fn replace_keeps_other_indices_and_updates_the_slot() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11, 12]);
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        for i in 0..3 {
            dom.child_at(&mut memo, 1, i);
        }
        dom.replace(&mut memo, 1, 1, 99);
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(10));
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(99));
        assert_eq!(dom.child_at(&mut memo, 1, 2), Some(12));
        assert_eq!(dom.child_count(&mut memo, 1), 3);
        assert_eq!(dom.item_calls, 3);
    }

    #[test]
    fn text_on_element_invalidates_its_children() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11]);
        assert_eq!(dom.child_count(&mut memo, 1), 2);
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(10));
        dom.set_text(&mut memo, 1, 77);
        assert_eq!(dom.child_count(&mut memo, 1), 1);
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(77));
        assert_eq!(dom.child_at(&mut memo, 1, 1), None);
        // The live list handle is still reused.
        assert_eq!(dom.child_nodes_calls, 1);
    }

    #[test]
    fn insert_before_unknown_reference_drops_the_lookups() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11]);
        assert_eq!(dom.child_count(&mut memo, 1), 2);
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(10));
        // Reference 11 was never looked up, so its index is unknown.
        memo.note_child_inserted_before(1, 11, 99);
        assert_eq!(memo.cached_child_count(1), None);
        assert_eq!(memo.cached_child_at(1, 0), None);
        assert_eq!(memo.cached_child_list(1), Some(1));
    }

    #[test]
    fn insert_before_known_reference_shifts() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11, 12]);
        for i in 0..3 {
            dom.child_at(&mut memo, 1, i);
        }
        dom.children.get_mut(&1).unwrap().insert(1, 99);
        memo.note_child_inserted_before(1, 11, 99);
        assert_eq!(dom.child_at(&mut memo, 1, 0), Some(10));
        assert_eq!(dom.child_at(&mut memo, 1, 1), Some(99));
        assert_eq!(dom.child_at(&mut memo, 1, 2), Some(11));
        assert_eq!(dom.item_calls, 3);
    }

    #[test]
    fn clear_drops_everything() {
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        dom.set_children(1, vec![10, 11]);
        dom.node_type(&mut memo, 10);
        dom.child_at(&mut memo, 1, 0);
        memo.clear();
        assert_eq!(memo.cached_node_type(10), None);
        assert_eq!(memo.cached_child_list(1), None);
        assert_eq!(memo.cached_child_at(1, 0), None);
        dom.node_type(&mut memo, 10);
        dom.child_at(&mut memo, 1, 0);
        assert_eq!(dom.node_type_calls, 2);
        assert_eq!(dom.child_nodes_calls, 2);
        assert_eq!(dom.item_calls, 2);
    }

    #[test]
    fn append_without_a_known_length_drops_cached_items() {
        let mut memo = PatchMemo::new();
        memo.store_child_list(1, 5);
        memo.store_child_at(1, 0, Some(10));
        memo.note_append(1, 11);
        assert_eq!(memo.cached_child_at(1, 0), None);
        assert_eq!(memo.cached_child_list(1), Some(5));
    }

    /// The #214 shape: one click rewrites 1000 row texts (a 1000-way
    /// `UpdateText` on each row's own text child), addressed from the list's
    /// child list. Before the memo every row cost `getChildNodes` + `item`
    /// and every patch a `getNodeType`; with it the list walk happens once per
    /// flush and the node types once per handle, then nothing.
    #[test]
    fn a_thousand_row_text_update_walks_the_list_once() {
        const ROWS: u64 = 1000;
        let mut dom = FakeDom::new();
        let mut memo = PatchMemo::new();
        let rows: Vec<u64> = (0..ROWS).map(|i| 100 + i).collect();
        dom.set_children(1, rows.clone());
        for &row in &rows {
            dom.node_types.insert(row, 1);
            dom.node_types.insert(row + 10_000, 3);
            dom.set_children(row, vec![row + 10_000]);
            dom.node_types.insert(row + 10_000, 3);
        }

        // Flush 1: every row resolves its child at index 0 and updates its text.
        memo.begin_flush();
        for (i, &row) in rows.iter().enumerate() {
            assert_eq!(dom.node_type(&mut memo, row), 1);
            let text = dom.child_at(&mut memo, 1, i).unwrap();
            assert_eq!(text, row);
            assert_eq!(dom.node_type(&mut memo, text), 1);
            let leaf = dom.child_at(&mut memo, text, 0).unwrap();
            assert_eq!(leaf, row + 10_000);
            assert_eq!(dom.node_type(&mut memo, leaf), 3);
            memo.note_children_replaced(leaf); // setTextContent on a text node: no children to drop
        }
        assert_eq!(
            dom.child_nodes_calls,
            1 + ROWS as usize,
            "the list and each row's child list, once each"
        );
        assert_eq!(
            dom.item_calls,
            ROWS as usize * 2,
            "one item per child lookup"
        );
        assert_eq!(
            dom.node_type_calls,
            ROWS as usize * 2,
            "one get-node-type per distinct handle (row, text leaf)"
        );

        // Flush 2 (the next click): the child list is re-walked once (begin_flush
        // drops the per-flush items), but the handles' node types are reused and
        // the list handle is not re-minted.
        let before = (
            dom.child_nodes_calls,
            dom.item_calls,
            dom.node_type_calls,
            dom.length_calls,
        );
        memo.begin_flush();
        for (i, &row) in rows.iter().enumerate() {
            let text = dom.child_at(&mut memo, 1, i).unwrap();
            assert_eq!(text, row);
            assert_eq!(dom.node_type(&mut memo, row), 1);
            assert_eq!(dom.node_type(&mut memo, text), 1);
            let leaf = dom.child_at(&mut memo, text, 0).unwrap();
            assert_eq!(leaf, row + 10_000);
            assert_eq!(dom.node_type(&mut memo, leaf), 3);
        }
        assert_eq!(
            (
                dom.child_nodes_calls,
                dom.item_calls,
                dom.node_type_calls,
                dom.length_calls
            ),
            (before.0, before.1 + ROWS as usize * 2, before.2, before.3),
            "the second flush re-walks the lists but asks for no node type again"
        );
    }
}
