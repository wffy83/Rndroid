// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Storage/lifetime of ViewGroup's private temporary ordered-child list.
//! Only active traversals may populate it. The last traversal retires residual
//! entries even after failure; selected entries remain independently owned.
use std::collections::TryReserveError;
use std::sync::{Arc, Mutex};

struct State<T> { values: Vec<T>, traversals: usize }
pub(super) struct List<T> { state: Mutex<State<T>> }
pub(super) enum InsertError<T> { Bounds(T), Allocation(T) }

impl<T> List<T> {
    pub(super) fn new(capacity: usize) -> Result<Arc<Self>, TryReserveError> {
        let mut values = Vec::new();
        values.try_reserve_exact(capacity)?;
        Ok(Arc::new(Self { state: Mutex::new(State { values, traversals: 0 }) }))
    }
    pub(super) fn borrow(self: &Arc<Self>) -> Lease<T> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).traversals += 1;
        Lease(Arc::new(Traversal { list: self.clone() }))
    }
    fn retire(&self, mut values: Vec<T>) {
        // Destructors can reenter this SAME list. Publish empty before releasing
        // values, and never hold its storage lock while targets/code retire.
        values.clear();
        let former = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.values.is_empty() && state.values.capacity() < values.capacity() {
                Some(std::mem::replace(&mut state.values, values))
            } else { None }
        };
        drop(former);
    }
}

struct Traversal<T> { list: Arc<List<T>> }
impl<T> Drop for Traversal<T> {
    fn drop(&mut self) {
        let values = {
            let mut state = self.list.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.traversals -= 1;
            (state.traversals == 0).then(|| std::mem::take(&mut state.values))
        };
        if let Some(values) = values { self.list.retire(values); }
    }
}
pub(super) struct Lease<T>(Arc<Traversal<T>>);
impl<T> Clone for Lease<T> {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}
impl<T> Lease<T> {
    pub(super) fn size(&self) -> usize {
        self.0.list.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.len()
    }
    pub(super) fn clear(&self) {
        let values = std::mem::take(&mut self.0.list.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).values);
        self.0.list.retire(values);
    }
    pub(super) fn reserve(&self, count: usize) -> Result<(), TryReserveError> {
        let mut state = self.0.list.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let additional = count.saturating_sub(state.values.len());
        state.values.try_reserve(additional)
    }
    pub(super) fn insert(&self, index: usize, value: T) -> Result<(), InsertError<T>> {
        let mut state = self.0.list.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if index > state.values.len() { return Err(InsertError::Bounds(value)); }
        if state.values.try_reserve(1).is_err() { return Err(InsertError::Allocation(value)); }
        state.values.insert(index, value);
        Ok(())
    }
    pub(super) fn get(&self, index: usize) -> Option<T> where T: Clone {
        self.0.list.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.get(index).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Target(Arc<AtomicUsize>);
    impl Drop for Target { fn drop(&mut self) { self.0.fetch_add(1, Ordering::SeqCst); } }
    fn insert<T>(lease: &Lease<T>, index: usize, value: T) {
        assert!(lease.insert(index, value).is_ok());
    }
    #[test]
    fn last_traversal_retires_residuals_but_selected_value_survives() {
        let drops = Arc::new(AtomicUsize::new(0));
        let list = List::new(2).unwrap();
        let traversal = list.borrow();
        traversal.reserve(2).unwrap();
        insert(&traversal, 0, Arc::new(Target(drops.clone())));
        insert(&traversal, 1, Arc::new(Target(drops.clone())));
        let selected = traversal.get(0).unwrap();
        let callback = traversal.clone();
        drop(traversal);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(callback); // failure/early-return need not reach explicit clear
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(list.borrow().size(), 0);
        drop(selected);
        assert_eq!(drops.load(Ordering::SeqCst), 2);
    }
    #[test]
    fn reentrant_traversal_keeps_same_list_and_original_explicit_clear() {
        let list = List::new(0).unwrap();
        let outer = list.borrow();
        insert(&outer, 0, 10);
        {
            let inner = list.borrow();
            insert(&inner, 1, 20);
        } // inner failure cannot erase the still-active outer traversal's state
        assert_eq!(outer.get(1), Some(20));
        let inner = list.borrow();
        inner.clear(); // original explicit clear remains visible to outer
        assert_eq!(outer.size(), 0);
        insert(&inner, 0, 30);
        drop(inner);
        assert_eq!(outer.get(0), Some(30));
        drop(outer);
        assert_eq!(list.borrow().size(), 0);
    }
    #[test]
    fn retirement_reentry_does_not_overwrite_new_entries_or_hold_storage_lock() {
        struct Reenter(Option<Box<dyn FnOnce()>>);
        impl Drop for Reenter { fn drop(&mut self) { if let Some(f) = self.0.take() { f(); } } }
        let list = List::new(2).unwrap();
        let next = Arc::new(Mutex::new(None));
        let weak = Arc::downgrade(&list);
        let saved = next.clone();
        let outer = list.borrow();
        insert(&outer, 0, Reenter(Some(Box::new(move || {
            let inner = weak.upgrade().unwrap().borrow();
            insert(&inner, 0, Reenter(None));
            *saved.lock().unwrap() = Some(inner);
        }))));
        drop(outer);
        let next = next.lock().unwrap().take().unwrap();
        assert_eq!(next.size(), 1);
        drop(next);
        assert_eq!(list.borrow().size(), 0);
    }
    #[test]
    fn scope_retirement_breaks_the_owner_entry_owner_cycle() {
        struct Owner { list: Arc<List<Arc<Owner>>> }
        let owner = Arc::new(Owner { list: List::new(1).unwrap() });
        let weak = Arc::downgrade(&owner);
        let traversal = owner.list.borrow();
        insert(&traversal, 0, owner.clone());
        drop(owner);
        assert!(weak.upgrade().is_some()); // list's entry keeps the real owner alive
        drop(traversal); // this guard is external to that cycle, so Drop is reachable
        assert!(weak.upgrade().is_none());
    }
}
