// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original View onSave/onRestore superclass bodies. State fields remain in
//! View.BaseSavedState; no View lease is saved as Parcelable resident data.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{View, ViewObject};
use crate::native_abs_saved_state::{SavedState, SavedStateLease};
use native_handler_runtime::CallbackFailure;
use crate::native_view_base_saved_state::{BaseSavedState, BaseSavedStateFields, AUTOFILL_ID, IS_AUTOFILLED,
    START_ACTIVITY_REQUESTED_WHO_SAVED};
use std::sync::{Arc, Mutex};

/// The original same SparseArray<Parcelable> hierarchy object. Stored values
/// are resident states; each synchronous virtual/Parcel consumer roots them.
pub type HierarchyState = Arc<Mutex<crate::native_sparse_array::SparseArray<SavedState>>>;

const SAVE_STATE_CALLED: i32 = 0x0002_0000;
const LAST_APP_AUTOFILL_ID: i32 = i32::MAX / 2;
const IS_AUTOFILLED_FLAG: i32 = 0x0001_0000;
const AUTOFILL_HIDE_HIGHLIGHT_FLAG: i32 = 0x0200;

impl View {
    /// Original dispatchSaveInstanceState base body, including live mID after
    /// the virtual callback and the mandatory super-called check before put.
    /// # Safety
    /// Complete actual receiver/source and same hierarchy owner remain live.
    #[inline(always)]
    pub unsafe fn dispatch_save_instance_state_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, container: Option<&HierarchyState>) -> Result<(), CallbackFailure> {
        self.dispatch_save_instance_state_super_shared(receiver.as_view_object(), container)
    }
    #[inline(never)]
    unsafe fn dispatch_save_instance_state_super_shared(&self,
        receiver: &dyn ViewObject, container: Option<&HierarchyState>) -> Result<(), CallbackFailure> {
        let enabled = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.id != -1 && fields.view_flags & 0x10000 == 0
        };
        if !enabled { return Ok(()); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !SAVE_STATE_CALLED;
        let state = receiver.on_save_instance_state()?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & SAVE_STATE_CALLED == 0 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Derived class did not call super.onSaveInstanceState()".to_utf16_vec())));
        }
        if let Some(state) = state.as_ref() {
            let container = container.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let id = self.id();
            let retired = container.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .put(id, state.resident())?;
            drop(retired);
        }
        Ok(())
    }

    /// Original restore ignores the save-enabled bit. No field/container loan
    /// spans the actual subclass callback or its super-called failure.
    /// # Safety
    /// Same actual receiver/source, state object and original owner thread.
    #[inline(always)]
    pub unsafe fn dispatch_restore_instance_state_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, container: Option<&HierarchyState>) -> Result<(), CallbackFailure> {
        self.dispatch_restore_instance_state_super_shared(receiver.as_view_object(), container)
    }
    #[inline(never)]
    unsafe fn dispatch_restore_instance_state_super_shared(&self,
        receiver: &dyn ViewObject, container: Option<&HierarchyState>) -> Result<(), CallbackFailure> {
        let id = self.id();
        if id == -1 { return Ok(()); }
        let container = container.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = container.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(id);
        let Some(state) = state else { return Ok(()); };
        let state = state.rooted()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !SAVE_STATE_CALLED;
        let result = receiver.on_restore_instance_state(Some(&state)).and_then(|()| {
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & SAVE_STATE_CALLED != 0 {
                return Ok(());
            }
            Err(native_throwable_sdk::illegal_state_message(Some(
                &"Derived class did not call super.onRestoreInstanceState()".to_utf16_vec())))
        });
        result
    }
    /// Original setter changes both flags when the autofilled value changes.
    /// # Safety
    /// The receiver is this same complete View on its hierarchy owner.
    pub(crate) unsafe fn set_autofilled(&self, receiver: &dyn ViewObject,
        filled: bool, hide: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if filled == (fields.private_flags3 & IS_AUTOFILLED_FLAG != 0) {
                return Ok(());
            }
            fields.private_flags3 = (fields.private_flags3 & !IS_AUTOFILLED_FLAG)
                | if filled { IS_AUTOFILLED_FLAG } else { 0 };
            fields.private_flags4 = (fields.private_flags4 & !AUTOFILL_HIDE_HIGHLIGHT_FLAG)
                | if hide { AUTOFILL_HIDE_HIGHLIGHT_FLAG } else { 0 };
        }
        receiver.invalidate()
    }
    /// Original superclass save with the flags and data from the same View.
    pub(crate) fn on_save_instance_state_super(&self)
        -> Result<Option<SavedStateLease>, CallbackFailure> {
        let data = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.private_flags |= SAVE_STATE_CALLED;
            let is_autofilled = fields.private_flags3 & IS_AUTOFILLED_FLAG != 0;
            let mut saved_data = 0;
            if fields.start_activity_request_who.is_some() {
                saved_data |= START_ACTIVITY_REQUESTED_WHO_SAVED;
            }
            if is_autofilled {
                saved_data |= IS_AUTOFILLED;
            }
            if fields.autofill_view_id > LAST_APP_AUTOFILL_ID {
                saved_data |= AUTOFILL_ID;
            }
            (saved_data != 0).then(|| BaseSavedStateFields {
                saved_data,
                start_activity_request_who_saved: fields.start_activity_request_who.clone(),
                is_autofilled,
                hide_highlight: fields.private_flags4 & AUTOFILL_HIDE_HIGHLIGHT_FLAG != 0,
                autofill_view_id: fields.autofill_view_id,
            })
        };
        let empty = crate::native_abs_saved_state::empty_state().rooted()?;
        let Some(data) = data else { return Ok(Some(empty)); };
        let state = Arc::new(BaseSavedState::with_initial_fields(Some(&empty), data)?);
        SavedState::new(state).rooted().map(Some)
    }
    /// Original superclass restore, including nullable input, actual Abs/Base
    /// fields and in-place AUTOFILL_ID consumption before the explicit-ID guard.
    /// # Safety
    /// Same serialized hierarchy/state and complete input/source lease. No
    /// state/View guard spans invalidation, Resources or diagnostics.
    #[inline(always)]
    pub unsafe fn on_restore_instance_state_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        state: Option<&SavedStateLease>) -> Result<(), CallbackFailure> {
        self.on_restore_instance_state_super_shared(receiver.as_view_object(), state)
    }
    #[inline(never)]
    unsafe fn on_restore_instance_state_super_shared(&self, receiver: &dyn ViewObject,
        state: Option<&SavedStateLease>) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= SAVE_STATE_CALLED;
        let Some(state) = state else { return Ok(()); };
        if state.object().abs_saved_state().is_none() {
            let class = state.object().class_name();
            // Java evaluates getId BEFORE entering ViewDebug.resolveId;
            // resolveId still obtains Context.Resources even for NO_ID.
            let id = receiver.get_id()?;
            let name = self.saved_state_diagnostic_id(id)?;
            let mut message = "Wrong state class, expecting View State but received class ".to_utf16_vec();
            message.extend(class.encode_utf16());
            message.extend(" instead. This usually happens when two views of different type have the same id in the same hierarchy. This view's id is ".encode_utf16());
            message.extend(name);
            message.extend(". Make sure other views do not use the same id.".encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let Some(field) = state.object().view_base_saved_state() else { return Ok(()); };
        let base = field.downcast_ref::<BaseSavedState>().ok_or_else(|| CallbackFailure::new(InvalidBaseField))?;
        if base.with_fields(|fields| fields.saved_data & START_ACTIVITY_REQUESTED_WHO_SAVED != 0) {
            let who = base.with_fields(|fields| fields.start_activity_request_who_saved.clone());
            let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .start_activity_request_who, who);
            drop(retired);
        }
        if base.with_fields(|fields| fields.saved_data & IS_AUTOFILLED != 0) {
            let filled = base.with_fields(|fields| fields.is_autofilled);
            let hide = base.with_fields(|fields| fields.hide_highlight);
            self.set_autofilled(receiver, filled, hide)?;
        }
        if base.with_fields(|fields| fields.saved_data & AUTOFILL_ID != 0) {
            base.with_fields(|fields| fields.saved_data &= !AUTOFILL_ID);
            let explicit = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .private_flags3 & 0x4000_0000 != 0;
            if explicit {
                if crate::native_log_output::is_loggable("View.Autofill", 3) {
                    let restored = base.with_fields(|fields| fields.autofill_view_id);
                    let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).autofill_id.clone();
                    let mut message = format!("onRestoreInstanceState(): not setting autofillId to {restored} because view explicitly set it to ")
                        .to_utf16_vec();
                    match current { Some(id) => message.extend(id.to_utf16()), None => message.extend("null".encode_utf16()) }
                    crate::native_log_output::record_utf16(0, 3, &"View.Autofill".to_utf16_vec(), &message);
                }
            } else {
                let id = base.with_fields(|fields| fields.autofill_view_id);
                let retired = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.autofill_view_id = id;
                    fields.autofill_id.take()
                };
                drop(retired);
            }
        }
        Ok(())
    }
    unsafe fn saved_state_diagnostic_id(&self, id: i32) -> Result<Vec<u16>, CallbackFailure> {
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?;
        if id < 0 { return Ok("NO_ID".to_utf16_vec()); }
        let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let names = (|| {
            let mut result = crate::native_system_resources::reference_resource_type_name(resources.borrowed_handle(), id as u32)?;
            result.push(u16::from(b'/'));
            result.extend(crate::native_system_resources::reference_resource_entry_name(resources.borrowed_handle(), id as u32)?);
            Ok::<_, native_resources_read_abi::ResourceReadError>(result)
        })();
        match names {
            Ok(name) => Ok(name),
            Err(error) if error.not_found => Ok(format!("id/0x{:X}", id as u32).to_utf16_vec()),
            Err(error) => Err(super::resource_failure(error)),
        }
    }
}

impl super::ViewGroup {
    pub(super) unsafe fn dispatch_saved_state_children(&self, container: Option<&HierarchyState>,
        restoring: bool) -> Result<(), CallbackFailure> {
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| {
                let enabled = child.inherited_view().fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x2000_0000 == 0;
                if !enabled { return Ok(()); }
                if restoring { child.dispatch_restore_instance_state(container) }
                else { child.dispatch_save_instance_state(container) }
            })?;
        }
        Ok(())
    }
}
#[derive(Debug)]
struct InvalidBaseField;
impl std::fmt::Display for InvalidBaseField {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Native saved-state provider did not project its actual BaseSavedState field")
    }
}
impl std::error::Error for InvalidBaseField {}
