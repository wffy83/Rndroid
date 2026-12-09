// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/UndoManager.java
// Copyright (C) 2013 The Android Open Source Project

//! The original UndoManager owns its working state and two history stacks.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_array_map;
use native_handler_runtime::CallbackFailure;
use std::any::Any;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, Weak};

mod persistence;

/// Same original data object's identity. This inward edge is used only while
/// the actual Editor caller/its TextView root is held; no API result publishes
/// a bare weak data value as an outward UndoOwner reference.
pub trait UndoData: Send + Sync {
    /// Original whole data-object identity, never an UndoOwner/API envelope.
    fn identity(&self) -> usize;
}
/// Original UndoOwner, preserving its same tag, manager and inward Editor data edge.
pub struct UndoOwner {
    tag: String,
    manager: Weak<UndoManager>,
    data: Mutex<Option<Weak<dyn UndoData>>>,
    operation_count: AtomicI32,
}

/// The actual operation stored by the original owner, with its undo/redo bodies.
pub trait UndoOperation: Any + Send + Sync {
    /// Same runtime class used by getLastOperation.
    fn as_any(&self) -> &dyn Any;
    /// Reverses this operation on its original data.
    fn undo(&self) -> Result<(), CallbackFailure>;
    /// Reapplies this operation on its original data.
    fn redo(&self) -> Result<(), CallbackFailure>;
    /// The original Parcelable class name.
    fn parcel_class_name(&self) -> &'static str;
    /// Writes the concrete operation after UndoManager's owner and class fields.
    fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure>;
}

struct Operation {
    owner: Arc<UndoOwner>,
    body: Arc<dyn UndoOperation>,
}

impl Drop for Operation {
    fn drop(&mut self) {
        // UndoManager.removeOwner deliberately keeps its tag-to-owner entry.
        let previous = self.owner.operation_count.fetch_sub(1, Ordering::Relaxed);
        debug_assert!(previous > 0);
    }
}

struct UndoState {
    commit_id: i32,
    can_merge: bool,
    executed: bool,
    label: Option<crate::native_spannable::TextRef>,
    operations: Vec<Operation>,
}

impl UndoState {
    fn matches(&self, owners: Option<&[Arc<UndoOwner>]>) -> bool {
        owners.is_none_or(|owners| self.operations.iter().any(|operation| {
            owners.iter().any(|owner| Arc::ptr_eq(owner, &operation.owner))
        }))
    }

    fn has_only_owner(&self, owner: &Arc<UndoOwner>) -> bool {
        self.operations.iter().all(|operation| Arc::ptr_eq(owner, &operation.owner))
    }

    fn last_for<T: UndoOperation>(&self, owner: &Arc<UndoOwner>) -> Option<Arc<dyn UndoOperation>> {
        self.operations.iter().rev().find(|operation| Arc::ptr_eq(owner, &operation.owner))
            .filter(|operation| operation.body.as_any().is::<T>())
            .map(|operation| operation.body.clone())
    }
}
struct Fields {
    owners: native_array_map::ArrayMap<String, Arc<UndoOwner>>,
    update_count: i32,
    history_size: i32,
    commit_id: i32,
    in_undo: bool,
    merged: bool,
    working: Option<UndoState>,
    undos: Vec<UndoState>,
    redos: Vec<UndoState>,
}
/// Original manager allocation and its same owners/undo/redo collection fields.
pub struct UndoManager {
    fields: Mutex<Fields>,
}

impl Fields {
    fn new_working(&mut self) {
        let id = self.commit_id;
        self.commit_id = id.wrapping_add(1);
        if self.commit_id < 0 {
            self.commit_id = 1;
        }
        self.working = Some(UndoState {
            commit_id: id, can_merge: true, executed: false, label: None, operations: Vec::new(),
        });
    }

    fn push_working(&mut self, retired: &mut Vec<UndoState>) -> Result<(), CallbackFailure> {
        let count = self.undos.len() + 1;
        let has_data = !self.working.as_ref().ok_or_else(during_update)?.operations.is_empty();
        if has_data {
            self.undos.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        let excess = usize::try_from(self.history_size).map_or(0, |size| count.saturating_sub(size));
        retired.try_reserve(excess + if has_data { self.redos.len() } else { 1 })
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let working = self.working.take().expect("update state checked");
        if has_data {
            if let Some(previous) = self.undos.last_mut() {
                previous.executed = true;
            }
            self.undos.push(working);
            retired.append(&mut self.redos);
        } else {
            retired.push(working);
        }
        let trim = excess.min(self.undos.len());
        retired.extend(self.undos.drain(..trim));
        Ok(())
    }
}
impl UndoManager {
    /// Original capacity-1 owner table and initially empty history stacks.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let owners = native_array_map::ArrayMap::try_with_capacity(1)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(Arc::new(Self { fields: Mutex::new(Fields {
            owners, update_count: 0, history_size: 20, working: None, commit_id: 1,
            in_undo: false, merged: false, undos: Vec::new(), redos: Vec::new(),
        }) }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// The selected original getOwner("Editor", same Editor) call. Enclosing
    /// edges are inward; the Editor stack/outer View lease covers this whole
    /// call and any failure. Restored owners/foreign data have no cold producer.
    pub fn get_owner(self: &Arc<Self>, tag: Option<&str>, data: Option<&Arc<dyn UndoData>>)
        -> Result<Arc<UndoOwner>, CallbackFailure> {
        let tag = tag.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"tag can't be null".to_utf16_vec())))?;
        let data = data.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"data can't be null".to_utf16_vec())))?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .owners.get(tag).cloned();
        if let Some(owner) = previous {
            let old = owner.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(old) = old {
                let old = old.upgrade().ok_or_else(|| boundary("UndoOwner data requires its original outward Editor root"))?;
                if old.identity() != data.identity() {
                    return Err(boundary("UndoManager existing different data's Object.toString/IllegalStateException is unpaired"));
                }
            } else {
                *owner.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::downgrade(data));
            }
            return Ok(owner);
        }
        let owner = Arc::new(UndoOwner { tag: tag.to_owned(), manager: Arc::downgrade(self),
            data: Mutex::new(Some(Arc::downgrade(data))), operation_count: AtomicI32::new(0) });
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .owners.insert(tag.to_owned(), owner.clone());
        drop(retired);
        Ok(owner)
    }
    /// Reads this same manager's original in-undo flag.
    pub fn is_in_undo(&self) -> bool {
        self.lock().in_undo
    }

    /// Opens the original possibly nested update.
    pub fn begin_update(&self) -> Result<(), CallbackFailure> {
        let mut fields = self.lock();
        if fields.in_undo {
            return Err(illegal_state("Can't begin update while performing undo/redo"));
        }
        if fields.update_count <= 0 {
            fields.new_working();
            fields.merged = false;
            fields.update_count = 0;
        }
        fields.update_count = fields.update_count.wrapping_add(1);
        Ok(())
    }

    /// Original unique-owner merge query. The selected EditOperation accepts
    /// transfer of its history state and makes the final edit-level merge decision.
    pub fn last_operation_unique<T: UndoOperation>(&self, owner: &Arc<UndoOwner>)
        -> Result<Option<Arc<dyn UndoOperation>>, CallbackFailure> {
        let mut fields = self.lock();
        let working = fields.working.as_ref().ok_or_else(during_update)?;
        if !fields.merged && working.operations.is_empty() {
            let last = fields.undos.last()
                .filter(|state| state.can_merge && !state.executed && state.has_only_owner(owner))
                .and_then(|state| state.last_for::<T>(owner));
            if last.is_some() {
                fields.working = fields.undos.pop();
                fields.merged = true;
                return Ok(last);
            }
        }
        Ok(working.last_for::<T>(owner))
    }

    /// Adds an operation using the original MERGE_MODE_NONE insertion path.
    pub fn add_operation(&self, owner: &Arc<UndoOwner>, body: Arc<dyn UndoOperation>)
        -> Result<(), CallbackFailure> {
        let mut fields = self.lock();
        let working = fields.working.as_mut().ok_or_else(during_update)?;
        if owner.manager.as_ptr() != self as *const Self {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Given operation's owner is not in this undo manager.".to_utf16_vec())));
        }
        if working.operations.iter().any(|operation| Arc::ptr_eq(&operation.body, &body)) {
            return Err(illegal_state("Undo state already holds this operation"));
        }
        working.operations.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        owner.operation_count.fetch_add(1, Ordering::Relaxed);
        working.operations.push(Operation { owner: owner.clone(), body });
        Ok(())
    }

    /// Ends an update, publishing its state only when the outer update ends.
    pub fn end_update(&self) -> Result<(), CallbackFailure> {
        let mut retired = Vec::new();
        let result = {
            let mut fields = self.lock();
            if fields.working.is_none() { return Err(during_update()); }
            if fields.update_count == 1 {
                fields.push_working(&mut retired)?;
            }
            fields.update_count = fields.update_count.wrapping_sub(1);
            Ok(())
        };
        drop(retired);
        result
    }

    /// Seals the current undo state for this owner, retaining nesting.
    pub fn commit_state(&self, owner: &Arc<UndoOwner>) -> Result<i32, CallbackFailure> {
        let mut retired = Vec::new();
        let result = {
            let mut fields = self.lock();
            let owners = Some(std::slice::from_ref(owner));
            if let Some(working) = fields.working.as_mut().filter(|state| !state.operations.is_empty()) {
                if !working.matches(owners) { return Ok(-1); }
                working.can_merge = false;
                let id = working.commit_id;
                fields.push_working(&mut retired)?;
                fields.new_working();
                fields.merged = true;
                id
            } else if let Some(previous) = fields.undos.last_mut().filter(|state| state.matches(owners)) {
                previous.can_merge = false;
                previous.commit_id
            } else {
                -1
            }
        };
        drop(retired);
        Ok(result)
    }

    /// Takes committed states from the undo stack and executes them in reverse order.
    pub fn undo(&self, owners: &[Arc<UndoOwner>], count: i32) -> Result<i32, CallbackFailure> {
        self.move_history(owners, count, false)
    }

    /// Takes committed states from the redo stack and executes them in forward order.
    pub fn redo(&self, owners: &[Arc<UndoOwner>], count: i32) -> Result<i32, CallbackFailure> {
        self.move_history(owners, count, true)
    }

    fn move_history(&self, owners: &[Arc<UndoOwner>], count: i32, redo: bool) -> Result<i32, CallbackFailure> {
        {
            let mut fields = self.lock();
            if fields.working.is_some() {
                return Err(illegal_state("Can't be called during an update"));
            }
            fields.in_undo = true;
            if !redo {
                if let Some(top) = fields.undos.last_mut() { top.executed = true; }
            }
        }
        let mut moved = 0;
        while moved < count {
            let state = {
                let mut fields = self.lock();
                let history = if redo { &mut fields.redos } else { &mut fields.undos };
                let Some(index) = history.iter().rposition(|state| state.matches(Some(owners))) else { break; };
                history.remove(index)
            };
            if redo {
                for operation in &state.operations { operation.body.redo()?; }
            } else {
                for operation in state.operations.iter().rev() { operation.body.undo()?; }
            }
            let mut fields = self.lock();
            let history = if redo { &mut fields.undos } else { &mut fields.redos };
            history.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            history.push(state);
            moved += 1;
        }
        self.lock().in_undo = false;
        Ok(moved)
    }
    /// Original forgetUndos over this manager's actual undo list.
    pub fn forget_undos(&self, owners: &[Arc<UndoOwner>], count: i32) -> Result<i32, CallbackFailure> {
        self.forget(false, owners, count)
    }
    /// Original forgetRedos over this manager's actual redo list.
    pub fn forget_redos(&self, owners: &[Arc<UndoOwner>], count: i32) -> Result<i32, CallbackFailure> {
        self.forget(true, owners, count)
    }
    fn forget(&self, redo: bool, owners: &[Arc<UndoOwner>], count: i32)
        -> Result<i32, CallbackFailure> {
        let mut retired = Vec::new();
        let removed = {
            let mut fields = self.lock();
            let history = if redo { &mut fields.redos } else { &mut fields.undos };
            let limit = if count < 0 { history.len() } else { (count as usize).min(history.len()) };
            retired.try_reserve(limit).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            let mut index = 0;
            while index < history.len() && retired.len() < limit {
                if history[index].matches(Some(owners)) {
                    retired.push(history.remove(index));
                } else {
                    index += 1;
                }
            }
            retired.len() as i32
        };
        drop(retired);
        Ok(removed)
    }
}

fn during_update() -> CallbackFailure { illegal_state("Must be called during an update") }
fn illegal_state(message: &'static str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
