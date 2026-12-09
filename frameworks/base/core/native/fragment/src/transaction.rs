// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/app/FragmentManager.java
//   Copyright (C) 2010 The Android Open Source Project

//! Non-back-stack transactions on the original FragmentManager and host Handler.
use crate::native_fragment::{FragmentManager, object::Fragment};
use native_handler_runtime::{CallbackFailure, MessageOptions, TypedEventDispatcher};
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

enum Operation {
    Replace { container_id: i32, fragment: Arc<Fragment> },
    Remove(Arc<Fragment>),
    SetHidden { fragment: Arc<Fragment>, hidden: bool },
}

/// Original FragmentTransaction allocation and its one-shot commit state.
pub struct BackStackRecord {
    manager: Arc<FragmentManager>,
    record: Mutex<Record>,
}

#[derive(Default)]
struct Record {
    operations: Vec<Operation>,
    committed: bool,
}

pub(super) struct PendingRecord(Vec<Operation>);

impl BackStackRecord {
    /// Original replace(int, Fragment, String) and doAddOp validation.
    pub fn replace(&self, container_id: i32, fragment: &Arc<Fragment>, tag: Option<&[u16]>) -> Result<()> {
        if container_id == 0 {
            return Err(argument("Must use non-zero containerViewId"));
        }
        let mut record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        if record.committed { return Err(state("commit already called")); }
        {
            let mut fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(manager) = fields.manager.as_ref().and_then(Weak::upgrade) {
                if !Arc::ptr_eq(&manager, &self.manager) {
                    return Err(state("Fragment already attached to a different FragmentManager"));
                }
            }
            fields.manager = Some(Arc::downgrade(&self.manager));
            if let Some(tag) = tag {
                if fields.tag.as_ref().is_some_and(|old| old.as_slice() != tag) {
                    return Err(state("Can't change tag of fragment"));
                }
                fields.tag = Some(Arc::new(tag.to_vec()));
            }
            if container_id == -1 { return Err(argument("Can't add fragment to container view with no id")); }
            if fields.fragment_id != 0 && fields.fragment_id != container_id {
                return Err(state("Can't change container ID of fragment"));
            }
            fields.fragment_id = container_id;
            fields.container_id = container_id;
        }
        record.operations.push(Operation::Replace { container_id, fragment: fragment.clone() });
        Ok(())
    }

    pub(super) fn remove(&self, fragment: Arc<Fragment>) -> Result<()> {
        self.add_operation(Operation::Remove(fragment))
    }

    pub(super) fn set_hidden(&self, fragment: Arc<Fragment>, hidden: bool) -> Result<()> {
        self.add_operation(Operation::SetHidden { fragment, hidden })
    }

    fn add_operation(&self, operation: Operation) -> Result<()> {
        let mut record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
        if record.committed {
            return Err(state("commit already called"));
        }
        record.operations.push(operation);
        Ok(())
    }

    /// Same commit to the original host Handler, with no back stack index.
    pub fn commit(&self) -> Result<i32> {
        let total = {
            let mut record = self.record.lock().unwrap_or_else(PoisonError::into_inner);
            if record.committed { return Err(state("commit already called")); }
            record.committed = true;
            std::mem::take(&mut record.operations)
        };
        self.manager.enqueue_record(PendingRecord(total))?;
        Ok(-1)
    }
}

struct ExecuteCommit(Weak<FragmentManager>);
impl TypedEventDispatcher<()> for ExecuteCommit {
    fn dispatch(&self, _event: ()) {
        unreachable!("fallible FragmentManager transaction callback");
    }

    fn try_dispatch(&self, _event: ()) -> Result<()> {
        if let Some(manager) = self.0.upgrade() {
            let has_pending = !manager.state.lock().unwrap_or_else(PoisonError::into_inner)
                .pending_actions.is_empty();
            if has_pending { manager.exec_pending_actions()?; }
        }
        Ok(())
    }
}

impl FragmentManager {
    /// Original beginTransaction uses this same manager and added collection.
    pub fn begin_transaction(self: &Arc<Self>) -> BackStackRecord {
        BackStackRecord { manager: self.clone(), record: Mutex::new(Record::default()) }
    }

    fn enqueue_record(&self, record: PendingRecord) -> Result<()> {
        let (host, needs_commit) = {
            let mut fields = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.state_saved {
                return Err(state("Can not perform this action after onSaveInstanceState"));
            }
            if let Some(reason) = &fields.no_transactions_because {
                return Err(state(&format!("Can not perform this action inside of {reason}")));
            }
            let host = fields.host.as_ref().and_then(Weak::upgrade)
                .filter(|_| !fields.destroyed)
                .ok_or_else(|| state("Activity has been destroyed"))?;
            let needs_commit = fields.pending_actions.is_empty();
            fields.pending_actions.push(record);
            (host, needs_commit)
        };
        if needs_commit {
            host.handler().typed(Arc::new(ExecuteCommit(self.same.clone())))
                .send((), MessageOptions::default()).map_err(CallbackFailure::new)?;
        }
        Ok(())
    }

    pub(super) fn execute_records(&self) -> Result<bool> {
        let mut executed = false;
        loop {
            let pending = {
                let mut fields = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                if fields.pending_actions.is_empty() { return Ok(executed); }
                fields.executing_actions = true;
                std::mem::take(&mut fields.pending_actions)
            };
            let result = pending.into_iter().try_for_each(|record| unsafe { self.execute_record(record) });
            self.state.lock().unwrap_or_else(PoisonError::into_inner).executing_actions = false;
            result?;
            executed = true;
        }
    }

    unsafe fn execute_record(&self, record: PendingRecord) -> Result<()> {
        for operation in record.0 {
            match operation {
                Operation::Replace { container_id, fragment } => unsafe {
                    self.execute_replace(container_id, fragment)?;
                },
                Operation::Remove(fragment) => unsafe { self.execute_remove(&fragment)? },
                Operation::SetHidden { fragment, hidden } => unsafe {
                    self.execute_set_hidden(&fragment, hidden)?;
                },
            }
        }
        self.dispatch_pending_menu_invalidation()
    }

    unsafe fn execute_replace(&self, container_id: i32, fragment: Arc<Fragment>) -> Result<()> {
        let (added, current) = {
            let fields = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.added.clone(), fields.current_state)
        };
        let mut already_added = false;
        for index in (0..added.size()).rev() {
            let Some(entry) = added.get(index)? else { continue; };
            let previous = crate::native_fragment::sdk_owner::inward_acquire(entry.as_reference())?;
            let same_container = previous.fields.lock().unwrap_or_else(PoisonError::into_inner)
                .container_id == container_id;
            if !same_container { continue; }
            if Arc::ptr_eq(&previous, &fragment) {
                already_added = true;
                continue;
            }
            let retired = {
                let _monitor = added.monitor().enter();
                added.remove(index)?
            };
            unsafe { self.retire_fragment(&previous)? };
            drop(retired);
        }
        if !already_added {
            let host = self.host()?;
            fragment.fields.lock().unwrap_or_else(PoisonError::into_inner).host =
                Some(Arc::downgrade(&host));
            self.add_fragment(&fragment, false)?;
            fragment.move_to(current)?;
        }
        Ok(())
    }

    unsafe fn execute_remove(&self, fragment: &Arc<Fragment>) -> Result<()> {
        let added = self.state.lock().unwrap_or_else(PoisonError::into_inner).added.clone();
        let retired = {
            let _monitor = added.monitor().enter();
            let index = added.index_of(&mut |value| match value {
                Some(entry) => {
                    let entry = unsafe { super::sdk_owner::inward_acquire(entry.as_reference())? };
                    Ok(Arc::ptr_eq(&entry, fragment))
                }
                None => Ok(false),
            })?;
            (index >= 0).then(|| added.remove(index)).transpose()?
        };
        let result = unsafe { self.retire_fragment(fragment) };
        drop(retired);
        result
    }

    unsafe fn retire_fragment(&self, fragment: &Arc<Fragment>) -> Result<()> {
        let (affects_menu, active_here) = {
            let mut fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.added = false;
            fields.removing = true;
            (
                fields.has_menu && fields.menu_visible,
                fields.index >= 0 && fields.manager.as_ref().is_some_and(|manager| manager.ptr_eq(&self.same)),
            )
        };
        if affects_menu {
            self.state.lock().unwrap_or_else(PoisonError::into_inner).need_menu_invalidate = true;
        }
        if active_here {
            unsafe { fragment.move_to(0)? };
            self.make_inactive(fragment)?;
        }
        Ok(())
    }

    unsafe fn execute_set_hidden(&self, fragment: &Arc<Fragment>, hidden: bool) -> Result<()> {
        let view = {
            let mut fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.hidden != hidden {
                fields.hidden = hidden;
                fields.hidden_changed = !fields.hidden_changed;
            }
            if !fields.hidden_changed {
                return Ok(());
            }
            fields.view.clone()
        };
        if let Some(view) = view {
            view.view_binding().rooted()?.view().set_visibility(if hidden { 8 } else { 0 })?;
        }
        let (affects_menu, hidden) = {
            let mut fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.hidden_changed = false;
            (fields.added && fields.has_menu && fields.menu_visible, fields.hidden)
        };
        if affects_menu {
            self.state.lock().unwrap_or_else(PoisonError::into_inner).need_menu_invalidate = true;
        }
        unsafe { fragment.callbacks.hidden_changed(fragment, hidden) }
    }
}

fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}

fn state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}
