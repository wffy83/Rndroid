// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Last MAIN traversal retires the private construction scratch, including on
//! failure. Queued chains are independently owned and never stored in a scope.
use std::{marker::PhantomData, rc::Rc, sync::atomic::{AtomicUsize, Ordering}};

pub(super) struct Scope<'a, F: FnOnce()> {
    active: &'a AtomicUsize,
    retire: Option<F>,
    _main: PhantomData<Rc<()>>,
}
impl<'a, F: FnOnce()> Scope<'a, F> {
    pub(super) fn enter(active: &'a AtomicUsize, retire: F) -> Self {
        active.fetch_add(1, Ordering::Relaxed);
        Self { active, retire: Some(retire), _main: PhantomData }
    }
}
impl<F: FnOnce()> Drop for Scope<'_, F> {
    fn drop(&mut self) {
        if self.active.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.retire.take().expect("one original scope retirement")();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Owner { active: AtomicUsize, scratch: Mutex<Option<Arc<Owner>>> }
    impl Owner {
        fn new() -> Arc<Self> {
            Arc::new(Self { active: AtomicUsize::new(0), scratch: Mutex::new(None) })
        }
        fn clear(&self) {
            let old = self.scratch.lock().unwrap().take();
            drop(old);
        }
    }

    #[test]
    fn failure_retires_cycle_but_keeps_accepted_queue_value() {
        let owner = Owner::new();
        let weak = Arc::downgrade(&owner);
        let queued = (|| -> Result<(), Option<Arc<Owner>>> {
            let _scope = Scope::enter(&owner.active, || owner.clear());
            *owner.scratch.lock().unwrap() = Some(owner.clone());
            // Work accepted before a later failure remains independently owned.
            let queued = owner.scratch.lock().unwrap().clone();
            Err(queued)
        })().unwrap_err();
        assert!(owner.scratch.lock().unwrap().is_none());
        drop(owner);
        assert!(weak.upgrade().is_some());
        drop(queued);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn inner_exit_does_not_clear_outer_partial_chain() {
        let owner = Owner::new();
        {
            let _outer = Scope::enter(&owner.active, || owner.clear());
            *owner.scratch.lock().unwrap() = Some(owner.clone());
            { let _inner = Scope::enter(&owner.active, || owner.clear()); }
            assert!(owner.scratch.lock().unwrap().is_some());
        }
        assert!(owner.scratch.lock().unwrap().is_none());
    }

    #[test]
    fn retirement_can_reenter_without_clearing_new_capture() {
        let active = AtomicUsize::new(0);
        let retired = std::cell::Cell::new(0);
        let nested = std::cell::RefCell::new(None);
        {
            let _scope = Scope::enter(&active, || {
                nested.replace(Some(Scope::enter(&active, || retired.set(retired.get() + 1))));
            });
        }
        assert_eq!(active.load(Ordering::Relaxed), 1);
        assert_eq!(retired.get(), 0);
        nested.borrow_mut().take();
        assert_eq!(active.load(Ordering::Relaxed), 0);
        assert_eq!(retired.get(), 1);
    }
}
