// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/UndoManager.java
// Copyright (C) 2013 The Android Open Source Project

//! UndoManager's API-34 history, owner-index and UndoState Parcel layout.
use super::{illegal_state, Operation, UndoManager, UndoOperation, UndoOwner, UndoState};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_text_utils::parcel::{read_char_sequence, write_char_sequence};
use std::collections::{btree_map::Entry, BTreeMap};
use std::sync::{atomic::{AtomicI32, Ordering}, Arc, Mutex};

type Result<T> = std::result::Result<T, CallbackFailure>;

struct StateWrite {
    commit_id: i32,
    can_merge: bool,
    executed: bool,
    label: Option<crate::native_spannable::TextRef>,
    operations: Vec<(Arc<UndoOwner>, Arc<dyn UndoOperation>)>,
}

impl From<&UndoState> for StateWrite {
    fn from(state: &UndoState) -> Self {
        Self {
            commit_id: state.commit_id,
            can_merge: state.can_merge,
            executed: state.executed,
            label: state.label.clone(),
            operations: state.operations.iter()
                .map(|op| (op.owner.clone(), op.body.clone())).collect(),
        }
    }
}

struct RestoredOwner {
    owner: Arc<UndoOwner>,
    operation_count: i32,
}

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<()> {
    proxy::write_int(parcel, value).map_err(status_to_callback_failure)
}

fn write_count(parcel: &mut BorrowedParcel<'_>, count: usize) -> Result<()> {
    let count = i32::try_from(count).map_err(|_| malformed("Invalid undo history count"))?;
    write_int(parcel, count)
}

fn read_int(parcel: &BorrowedParcel<'_>) -> Result<i32> {
    parcel.read().map_err(|status| status_to_callback_failure(status.into()))
}

fn read_count(parcel: &BorrowedParcel<'_>) -> Result<usize> {
    let count = read_int(parcel)?;
    usize::try_from(count).map_err(|_| malformed("Negative undo history count"))
}

fn malformed(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

impl UndoManager {
    /// Original UndoManager.saveInstanceState. No history lock spans Parcelable writes.
    pub fn save_instance_state(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        let (history_size, owner_count, undos, redos) = {
            let fields = self.lock();
            if fields.update_count > 0 {
                return Err(illegal_state("Can't save state while updating"));
            }
            (
                fields.history_size,
                fields.owners.len(),
                fields.undos.iter().rev().map(StateWrite::from).collect::<Vec<_>>(),
                fields.redos.iter().rev().map(StateWrite::from).collect::<Vec<_>>(),
            )
        };
        write_int(parcel, history_size)?;
        write_count(parcel, owner_count)?;
        let mut indices = BTreeMap::new();
        for (kind, history) in [(1, undos), (2, redos)] {
            for state in history {
                write_int(parcel, kind)?;
                write_int(parcel, state.commit_id)?;
                write_int(parcel, i32::from(state.can_merge))?;
                write_int(parcel, i32::from(state.executed))?;
                write_char_sequence(state.label.as_ref(), parcel, 0)?;
                write_count(parcel, state.operations.len())?;
                for (owner, operation) in state.operations {
                    let next_index = indices.len();
                    match indices.entry(Arc::as_ptr(&owner) as usize) {
                        Entry::Occupied(entry) => write_count(parcel, *entry.get())?,
                        Entry::Vacant(entry) => {
                            entry.insert(next_index);
                            write_count(parcel, next_index)?;
                            let tag: Vec<_> = owner.tag.encode_utf16().collect();
                            proxy::write_string16(parcel, Some(&tag)).map_err(status_to_callback_failure)?;
                            write_int(parcel, owner.operation_count.load(Ordering::Relaxed))?;
                        }
                    }
                    let class: Vec<_> = operation.parcel_class_name().encode_utf16().collect();
                    proxy::write_string16(parcel, Some(&class)).map_err(status_to_callback_failure)?;
                    operation.write_to_parcel(parcel)?;
                }
            }
        }
        write_int(parcel, 0)
    }

    /// Restores the original stacks through the actual declaring UndoOperation creator.
    /// Restored owners keep their original tag, then getOwner re-associates the Editor.
    pub fn restore_instance_state(
        self: &Arc<Self>,
        parcel: &BorrowedParcel<'_>,
        mut create: impl FnMut(&[u16], &BorrowedParcel<'_>) -> Result<Arc<dyn UndoOperation>>,
    ) -> Result<()> {
        if self.lock().update_count > 0 {
            return Err(illegal_state("Can't save state while updating"));
        }
        let history_size = read_int(parcel)?;
        let owner_count = read_count(parcel)?;
        let mut owners = BTreeMap::<usize, RestoredOwner>::new();
        let mut undos = Vec::new();
        let mut redos = Vec::new();
        loop {
            let kind = read_int(parcel)?;
            if kind == 0 {
                break;
            }
            let mut state = UndoState {
                commit_id: read_int(parcel)?,
                can_merge: read_int(parcel)? != 0,
                executed: read_int(parcel)? != 0,
                label: read_char_sequence(parcel)?,
                operations: Vec::new(),
            };
            let operation_count = read_count(parcel)?;
            for _ in 0..operation_count {
                let index = read_count(parcel)?;
                if index >= owner_count {
                    return Err(native_throwable_sdk::index_out_of_bounds_failure());
                }
                let restored = match owners.entry(index) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        let tag = proxy::read_string16_original(parcel)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let tag = String::from_utf16(&tag).map_err(|_| malformed("Invalid undo owner tag"))?;
                        let operation_count = read_int(parcel)?;
                        if operation_count <= 0 {
                            return Err(malformed("Invalid undo owner operation count"));
                        }
                        entry.insert(RestoredOwner {
                            owner: Arc::new(UndoOwner {
                                tag, manager: Arc::downgrade(self), data: Mutex::new(None),
                                operation_count: AtomicI32::new(0),
                            }),
                            operation_count,
                        })
                    }
                };
                let class = proxy::read_string16_original(parcel)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let body = create(&class, parcel)?;
                let count = restored.owner.operation_count.load(Ordering::Relaxed);
                if count >= restored.operation_count {
                    return Err(malformed("Too many operations for restored undo owner"));
                }
                restored.owner.operation_count.store(count + 1, Ordering::Relaxed);
                state.operations.push(Operation { owner: restored.owner.clone(), body });
            }
            if kind == 1 {
                undos.push(state);
            } else {
                redos.push(state);
            }
        }
        if owners.values().any(|saved| {
            saved.operation_count != saved.owner.operation_count.load(Ordering::Relaxed)
        }) {
            return Err(malformed("Incomplete restored undo owner history"));
        }
        undos.reverse();
        redos.reverse();

        // Keep the current history available until the new Parcel is decoded. Owner data and
        // old operations retire outside the manager guard, including on an invalid input.
        let retired = {
            let mut fields = self.lock();
            fields.history_size = history_size;
            for restored in owners.into_values() {
                let owner = restored.owner;
                fields.owners.insert(owner.tag.clone(), owner);
            }
            (
                std::mem::replace(&mut fields.undos, undos),
                std::mem::replace(&mut fields.redos, redos),
            )
        };
        drop(retired);
        Ok(())
    }
}
