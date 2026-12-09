// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Editor.java
// Copyright (C) 2012 The Android Open Source Project

//! Editor's original UndoManager and UndoInputFilter state in ParcelableParcel.
use super::{edit_operation::EditOperation, Editor};
use native_handler_runtime::CallbackFailure;
use crate::native_parcelable_parcel::ParcelableParcel;
use crate::native_spannable::TextRef;
use crate::native_undo_manager::{UndoData, UndoOwner};
use std::sync::{Arc, PoisonError};

impl Editor {
    pub(super) fn current_undo_owner(&self) -> Arc<UndoOwner> {
        self.undo_owner.lock().unwrap_or_else(PoisonError::into_inner).as_ref()
            .expect("original UndoOwner initialized").clone()
    }

    /// Original Editor.saveInstanceState, over this editor's actual history and filter.
    pub fn save_instance_state(&self) -> Result<Arc<ParcelableParcel>, CallbackFailure> {
        let state = ParcelableParcel::new();
        // The new state is exclusively accessible until the original write finishes.
        unsafe {
            state.get_parcel().with_parcel(|parcel| {
                self.undo_manager.save_instance_state(parcel)?;
                self.undo_filter.get().expect("original UndoInputFilter").save_instance_state(parcel)
            })?;
        }
        Ok(state)
    }

    /// Original Editor.restoreInstanceState, including binding the newly read UndoOwner to this Editor.
    ///
    /// # Safety
    /// Called on this editor's original View owner with exclusive use of the state Parcel for
    /// the duration of the concrete restore.
    pub unsafe fn restore_instance_state(
        self: &Arc<Self>,
        state: &Arc<ParcelableParcel>,
    ) -> Result<(), CallbackFailure> {
        state.get_parcel().with_parcel(|parcel| {
            self.undo_manager.restore_instance_state(parcel, |class, parcel| {
                if !class.iter().copied().eq(EditOperation::PARCEL_CLASS_NAME.encode_utf16()) {
                    return Err(native_throwable_sdk::class_cast_message(Some(class)));
                }
                Ok(EditOperation::from_parcel(self, parcel)?)
            })?;
            self.undo_filter.get().expect("original UndoInputFilter").restore_instance_state(parcel)
        })?;
        let data: Arc<dyn UndoData> = self.clone();
        let owner = self.undo_manager.get_owner(Some("Editor"), Some(&data))?;
        let previous = self.undo_owner.lock().unwrap_or_else(PoisonError::into_inner).replace(owner);
        drop(previous);
        Ok(())
    }

    /// The existing error value included in TextView.SavedState.
    pub fn saved_error(&self) -> Option<TextRef> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).error.clone()
    }

    /// Original flag used to resume the selection action state after regaining focus.
    pub fn set_frozen_with_focus(&self) {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).frozen_with_focus = true;
    }
}
