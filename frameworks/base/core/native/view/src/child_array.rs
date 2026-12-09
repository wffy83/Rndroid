// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Same original ViewGroup.mChildren array and captured-array source lifetime.
//! Insertion/removal/count/order remain ViewGroup's actual algorithms.
use super::{ViewBinding, ViewObject, ViewReference};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

type ChildPins = Arc<Vec<Option<ViewReference>>>;

/// Same original fixed-size View array and its live nullable slots. Only an
/// outward lease holds child sources; the resident array has a weak association.
pub struct ChildSlots { state: Mutex<ArrayState> }
pub(super) struct ArrayState {
    values: Vec<Option<Arc<dyn ViewObject>>>,
    revision: u64,
    // Erase only this private weak association: exposing the recursive
    // ArrayHold -> ViewReference -> View fields chain to every consuming crate
    // overflows cross-crate Send/Sync inference. The factory checks ArrayHold's
    // auto traits at coercion, and every upgrade restores that exact type.
    source: Option<Weak<dyn std::any::Any + Send + Sync>>,
}
impl std::ops::Deref for ArrayState {
    type Target = Vec<Option<Arc<dyn ViewObject>>>;
    fn deref(&self) -> &Self::Target { &self.values }
}
struct ArrayHold {
    // Retire the actual array before its admitted children and release code.
    array: Arc<ChildSlots>,
    pins: Mutex<ChildPins>,
}
#[derive(Clone)]
pub(super) struct ChildSnapshot {
    source: Option<Arc<ArrayHold>>,
    pins: Option<ChildPins>,
}
impl ChildSnapshot {
    pub(super) fn child(&self, index: usize) -> Option<ViewReference> {
        self.pins.as_ref().and_then(|pins| pins.get(index)).cloned().flatten()
    }
}
pub(super) struct PreparedChildren {
    values: Vec<Option<Arc<dyn ViewObject>>>,
    pins: Option<ChildPins>,
    source: Option<Arc<ArrayHold>>,
    revision: u64,
}
// Returned from publication and dropped only after original storage locks.
pub(super) struct RetiredChildren {
    _values: Vec<Option<Arc<dyn ViewObject>>>,
    _pins: Option<ChildPins>,
    _source: Option<Arc<ArrayHold>>,
}
impl ArrayState {
    pub(super) fn revision(&self) -> u64 { self.revision }
    fn source(&self) -> Option<Arc<ArrayHold>> {
        self.source.as_ref()?.upgrade().map(|source| source.downcast::<ArrayHold>()
            .unwrap_or_else(|_| unreachable!("only this array's actual holder factory publishes its weak source")))
    }
    pub(super) fn snapshot(&self) -> ChildSnapshot {
        let source = self.source();
        let pins = source.as_ref().map(|source| source.pins.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone());
        // Return the upgraded holder too: its last release must not run under
        // the caller's original array or hierarchy lock.
        ChildSnapshot { source, pins }
    }
    pub(super) fn matches(&self, prepared: &PreparedChildren) -> bool {
        self.revision == prepared.revision && match &prepared.source {
            Some(source) => self.source.as_ref().map_or(false, |actual|
                std::ptr::eq(actual.as_ptr().cast::<()>(), Arc::as_ptr(source).cast::<()>())),
            None => self.source.as_ref().map_or(true, |source| source.strong_count() == 0),
        }
    }
    pub(super) fn publish(&mut self, prepared: PreparedChildren) -> RetiredChildren {
        debug_assert!(self.matches(&prepared));
        let values = std::mem::replace(&mut self.values, prepared.values);
        let pins = prepared.source.as_ref().map(|source| std::mem::replace(
            &mut *source.pins.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            prepared.pins.expect("active array source has prepared child pins")));
        self.revision = self.revision.wrapping_add(1);
        RetiredChildren { _values: values, _pins: pins, _source: prepared.source }
    }
}
impl ChildSlots {
    pub(super) fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, ArrayState>> {
        self.state.lock()
    }
    /// Create the same nullable array. Child sources are accepted only when
    /// this array first crosses an actual outward field or traversal boundary.
    pub fn new(values: Vec<Option<Arc<dyn ViewObject>>>) -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(ArrayState { values, revision: 0, source: None }) })
    }
    fn accept(values: &[Option<Arc<dyn ViewObject>>], previous: Option<&ChildPins>)
        -> Result<ChildPins, CallbackFailure> {
        let mut pins = Vec::new();
        let result = (|| {
            pins.try_reserve_exact(values.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            // Reuse each exact already-accepted allocation across shifts. This
            // temporary index is linear in the array size, independent of the
            // number of outward aliases; it is not an object identity registry.
            let mut old = std::collections::HashMap::new();
            if let Some(previous) = previous {
                old.try_reserve(previous.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                for source in previous.iter().flatten() {
                    let target = source.0.current_target();
                    if let Some(allocation) = target.allocation.as_ref() {
                        old.insert(Arc::as_ptr(allocation) as *const () as usize, source);
                    }
                }
            }
            for child in values {
                pins.push(match child {
                    Some(child) => Some(match old.get(&(Arc::as_ptr(child) as *const () as usize)) {
                        Some(source) => (*source).clone(),
                        None => ViewBinding::from_allocation(child).rooted()?,
                    }),
                    None => None,
                });
            }
            Ok::<_, CallbackFailure>(())
        })();
        match result {
            Ok(()) => Ok(Arc::new(pins)),
            Err(error) => Err(error),
        }
    }
    pub(super) fn prepare(&self, revision: u64, values: Vec<Option<Arc<dyn ViewObject>>>)
        -> Result<PreparedChildren, CallbackFailure> {
        let prior = self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).snapshot();
        let pins = if prior.source.is_some() {
            match Self::accept(&values, prior.pins.as_ref()) {
                Ok(pins) => Some(pins),
                // New children retire before the prior snapshot and its pins.
                Err(error) => { drop(values); drop(prior); return Err(error); }
            }
        } else { None };
        Ok(PreparedChildren { values, pins, source: prior.source, revision })
    }
    /// Share this same array's one live source. Source acquisition occurs
    /// outside storage; a reentrant store or a newly published holder retries.
    pub fn rooted(self: &Arc<Self>) -> Result<ChildArrayLease, CallbackFailure> {
        loop {
            let (revision, values) = {
                let state = self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(source) = state.source() { return Ok(ChildArrayLease(source)); }
                let mut values = Vec::new();
                if values.try_reserve_exact(state.len()).is_err() {
                    drop(state);
                    return Err(native_throwable_sdk::out_of_memory_failure());
                }
                values.extend(state.iter().cloned());
                (state.revision, values)
            };
            let pins = match Self::accept(&values, None) {
                Ok(pins) => pins,
                Err(error) => return Err(error),
            };
            let source = Arc::new(ArrayHold { array: self.clone(), pins: Mutex::new(pins) });
            let mut state = self.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.revision != revision { drop(state); drop(values); drop(source); continue; }
            if let Some(existing) = state.source() {
                drop(state); drop(values); drop(source); return Ok(ChildArrayLease(existing));
            }
            let weak: Weak<ArrayHold> = Arc::downgrade(&source);
            state.source = Some(weak);
            drop(state); drop(values); return Ok(ChildArrayLease(source));
        }
    }
    /// Length of this backing array, including null and unused slots.
    pub fn size(&self) -> usize { self.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len() }
}
/// Same original backing array and its shared live child sources. Later stores
/// remain visible through every alias; no field publisher or selected wrapper.
#[derive(Clone)]
pub struct ChildArrayLease(Arc<ArrayHold>);
impl ChildArrayLease {
    pub(super) fn array(&self) -> &Arc<ChildSlots> { &self.0.array }
    pub(super) fn as_source(&self) -> native_application_abi::SourceLease {
        native_application_abi::SourceLease::Rust(self.0.clone())
    }
    /// Length of this captured backing array, including null and unused slots.
    pub fn size(&self) -> usize { self.0.array.size() }
    /// Store in this same array without resizing. All aliases observe the new
    /// slot; failures retain this array and its accepted sources through RETURN.
    pub fn set(&self, index: usize, child: Option<Arc<dyn ViewObject>>) -> Result<(), CallbackFailure> {
        // Bounds precede acceptance. The same holder stays alive through this
        // operation, and the original backing array cannot change length.
        let existing = {
            let state = self.0.array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(current) = state.get(index) else {
                drop(state); return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
            };
            match (current, child.as_ref()) {
                // Both strong handles remain live; match their allocation,
                // independent of duplicated trait-object vtables.
                (Some(current), Some(child)) if std::ptr::eq(
                    Arc::as_ptr(current).cast::<()>(), Arc::as_ptr(child).cast::<()>()) => Some(self.0.pins.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)[index].as_ref()
                    .expect("nonnull live array slot has accepted child source").clone()),
                _ => None,
            }
        };
        let source = match child.as_ref() {
            Some(child) => Some(match existing {
                Some(source) => source,
                None => ViewBinding::from_allocation(child).rooted()?,
            }),
            None => None,
        };
        // A capture may reenter stores. Apply this original slot assignment
        // afterward; retain those other committed slots instead of retrying a
        // whole-array proposal or accepting the same new target again.
        let mut state = self.0.array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut pins = self.0.pins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let retired_snapshot = if Arc::get_mut(&mut *pins).is_none() {
            let mut next = Vec::new();
            if next.try_reserve_exact(pins.len()).is_err() {
                // The child retires before the source that may hold its last pin.
                drop(pins); drop(state); drop(child); drop(source);
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
            next.extend(pins.iter().cloned());
            Some(std::mem::replace(&mut *pins, Arc::new(next)))
        } else { None };
        let old = std::mem::replace(&mut state.values[index], child);
        let old_source = std::mem::replace(&mut Arc::get_mut(&mut *pins)
            .expect("current array pins detached from actual old snapshots")[index], source);
        state.revision = state.revision.wrapping_add(1);
        drop(pins); drop(state);
        drop(old); drop(old_source); drop(retired_snapshot); Ok(())
    }
    pub(super) fn with_child<R>(&self, index: usize,
        call: impl FnOnce(&Arc<dyn ViewObject>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        self.with_optional_child(index, |child| call(child.ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
    /// Borrow the current nullable slot with its already accepted physical
    /// source. Invalid indices fail; escaping results must retain their own View.
    pub fn with_optional_child<R>(&self, index: usize,
        call: impl FnOnce(Option<&Arc<dyn ViewObject>>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        self.with_optional_child_in_read(index, |child, _source| call(child))
    }
    pub(super) fn with_child_in_read<R>(&self, index: usize,
        call: impl FnOnce(&Arc<dyn ViewObject>, Option<&super::ViewReadSource>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        self.with_optional_child_in_read(index, |child, source|
            call(child.ok_or_else(native_throwable_sdk::null_pointer_failure)?, source))
    }
    pub(super) fn with_optional_child_in_read<R>(&self, index: usize,
        call: impl FnOnce(Option<&Arc<dyn ViewObject>>, Option<&super::ViewReadSource>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let selected = {
            let state = self.0.array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.get(index).map(|child| (child.clone(), self.0.pins.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone()))
        };
        let (child, source) = selected.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
        // The exact selected child already has a physical source. Its original
        // constructor publication refreshes that same pin; field reads still
        // prepare the actual receiver only at their existing use boundary.
        let source = source.map(|source| super::ViewReadSource::physical(source, None));
        // Same ordered release on success and failure: the child retires before
        // the physical source that may hold the last Window/Context pin.
        let result = call(child.as_ref(), source.as_ref());
        drop(child); drop(source);
        result
    }
}

#[path = "child_list_storage.rs"]
mod child_list_storage;

/// The original private mPreSortedChildren list. Its active traversals own
/// actual View leases; the resident ViewGroup keeps only the empty reusable list.
pub(super) struct ChildList {
    values: Arc<child_list_storage::List<super::ViewReference>>,
}
impl ChildList {
    pub(super) fn new(capacity: usize) -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self { values: child_list_storage::List::new(capacity)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())? }))
    }
    pub(super) fn borrow(&self, parent: super::ViewReference) -> ChildListLease {
        ChildListLease { values: self.values.borrow(), parent }
    }
}

/// Same mutable list across reentrant traversals. No field snapshot, subscriber
/// or whole View field graph is stored here. The last active traversal retires
/// residual temporary entries; error carriers keep only their selected objects.
#[derive(Clone)]
pub(super) struct ChildListLease {
    values: child_list_storage::Lease<super::ViewReference>,
    // Retire list entries before this parent's original allocation/code RETURN.
    parent: super::ViewReference,
}
impl ChildListLease {
    pub(super) fn size(&self) -> usize { self.values.size() }
    pub(super) fn clear(&self) { self.values.clear(); }
    pub(super) fn reserve(&self, count: usize) -> Result<(), CallbackFailure> {
        self.values.reserve(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }
    pub(super) fn insert(&self, index: usize, child: super::ViewReference) -> Result<(), CallbackFailure> {
        self.values.insert(index, child).map_err(|failure| {
            match failure {
                child_list_storage::InsertError::Bounds(_) => native_throwable_sdk::index_out_of_bounds_message(None),
                child_list_storage::InsertError::Allocation(_) => native_throwable_sdk::out_of_memory_failure(),
            }
        })
    }
    pub(super) fn child(&self, index: usize) -> Result<super::ViewReference, CallbackFailure> {
        self.values.get(index).ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))
    }
    pub(super) fn with_child<R>(&self, index: usize,
        call: impl FnOnce(&Arc<dyn ViewObject>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let child = self.child(index)?;
        call(&child.allocation()?)
    }
    pub(super) fn with_child_in_read<R>(&self, index: usize,
        call: impl FnOnce(&Arc<dyn ViewObject>, &super::ViewReadSource) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let child = self.child(index)?;
        // The actual field read still uses that View's unconverted owner path.
        // Selecting/holding a list entry itself does not construct field support.
        child.with_read(|read| call(&read.receiver.allocation()?, read.receiver))
    }
}
