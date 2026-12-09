// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView.SavedState on the existing View and Window Parcelable path.

use super::{
    super::{list_binding::{lock, set_checked_id, CheckedIds}, view::{SyncMode, INVALID_POSITION}},
    ListView, Result,
};
use crate::{
    native_abs_saved_state::{
        AbsSavedState, SavedState, SavedStateCreator, SavedStateLease, SavedStateObject,
    },
    native_sparse_boolean_array::{Object as CheckedPositions, SparseBooleanArray},
    native_view::BaseSavedState,
};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use std::{any::Any, sync::{Arc, Mutex}};

const CLASS: &str = "android.widget.AbsListView$SavedState";

pub(super) struct Snapshot {
    selected_id: i64,
    first_id: i64,
    top: i32,
    position: i32,
    height: i32,
    filter: Option<Vec<u16>>,
    in_action_mode: bool,
    checked_count: i32,
    checked: Option<Arc<CheckedPositions>>,
    checked_ids: Option<CheckedIds>,
}

struct ListSavedState {
    base: BaseSavedState,
    value: Arc<Snapshot>,
}

impl SavedStateObject for ListSavedState {
    fn class_name(&self) -> &'static str {
        CLASS
    }

    fn describe_contents(&self) -> Result<i32> {
        Ok(self.base.describe_contents())
    }

    fn object_to_string_utf16(&self, identity_hash_code: i32) -> Result<Vec<u16>> {
        let value = &self.value;
        let null = crate::native_view::declaration_name!("null");
        let mut text: Vec<u16> = format!(
            "AbsListView.SavedState{{{:x} selectedId={} firstId={} viewTop={} position={} height={} filter=",
            identity_hash_code, value.selected_id, value.first_id, value.top, value.position, value.height,
        ).encode_utf16().collect();
        text.extend_from_slice(value.filter.as_deref().unwrap_or(null));
        text.extend_from_slice(crate::native_view::declaration_name!(" checkState="));
        if let Some(states) = &value.checked {
            text.extend(states.fields().to_string_utf16()?);
        } else {
            text.extend_from_slice(null);
        }
        text.push(b'}' as u16);
        Ok(text)
    }

    fn abs_saved_state(&self) -> Option<&AbsSavedState> {
        Some(self.base.abs_saved_state())
    }

    fn view_base_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> {
        Some(&self.base)
    }

    fn abs_list_view_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> {
        Some(self)
    }

    unsafe fn write_to_parcel(
        &self,
        destination: Option<&mut BorrowedParcel<'_>>,
        flags: i32,
    ) -> Result<()> {
        let out = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.base.write_to_parcel(Some(out), flags)? };
        let data = &self.value;
        proxy::write_long(out, data.selected_id).map_err(status_to_callback_failure)?;
        proxy::write_long(out, data.first_id).map_err(status_to_callback_failure)?;
        write_int(out, data.top)?;
        write_int(out, data.position)?;
        write_int(out, data.height)?;
        proxy::write_string16(out, data.filter.as_deref()).map_err(status_to_callback_failure)?;
        write_int(out, i32::from(data.in_action_mode))?;
        write_int(out, data.checked_count)?;
        if let Some(values) = data.checked.as_ref() {
            let values = values.fields();
            let count = values.size();
            write_int(out, count)?;
            for index in 0..count {
                write_int(out, values.key_at(index)?)?;
                write_int(out, i32::from(values.value_at(index)?))?;
            }
        } else {
            write_int(out, -1)?;
        }
        let checked_ids = data.checked_ids.as_ref().map(|values| lock(values));
        let count = checked_ids.as_ref().map_or(0, |values| values.len() as i32);
        write_int(out, count)?;
        if let Some(values) = checked_ids {
            for (id, position) in values.iter() {
                proxy::write_long(out, *id).map_err(status_to_callback_failure)?;
                write_int(out, *position)?;
            }
        }
        Ok(())
    }
}

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<()> {
    proxy::write_int(parcel, value).map_err(status_to_callback_failure)
}

fn no_scalar_data(source: &BorrowedParcel<'_>) -> bool {
    source.get_data_size().saturating_sub(source.get_data_position()) < 4
}

pub(crate) fn create_from_parcel(
    source: Option<&BorrowedParcel<'_>>,
    creator: &dyn SavedStateCreator,
) -> Result<SavedStateLease> {
    let (base, _bridge) = BaseSavedState::read_fields(source, creator)?;
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let selected_id = proxy::read_long(source);
    let first_id = proxy::read_long(source);
    let top = proxy::read_int(source);
    let position = proxy::read_int(source);
    let height = proxy::read_int(source);
    let filter = proxy::read_string16_original(source)?;
    let in_action_mode = (proxy::read_int(source) as i8) != 0;
    let checked_count = proxy::read_int(source);
    let count = proxy::read_int(source);
    let checked = if count >= 0 {
        let mut values = SparseBooleanArray::with_capacity(count)?;
        for _ in 0..count {
            let position = proxy::read_int(source);
            let checked = (proxy::read_int(source) as i8) == 1;
            values.append(position, checked)?;
            // Parcel returns zero without moving the cursor at the end. All
            // remaining default records would overwrite this same sparse key.
            if position == 0 && !checked && no_scalar_data(source) { break; }
        }
        Some(CheckedPositions::new(values))
    } else {
        None
    };
    let count = proxy::read_int(source);
    let checked_ids = if count > 0 {
        let mut values = Vec::new();
        for _ in 0..count {
            let id = proxy::read_long(source);
            let position = proxy::read_int(source);
            set_checked_id(&mut values, id, Some(position))?;
            if id == 0 && position == 0 && no_scalar_data(source) { break; }
        }
        Some(Arc::new(Mutex::new(values)))
    } else {
        None
    };
    let value = Arc::new(Snapshot {
        selected_id,
        first_id,
        top,
        position,
        height,
        filter,
        in_action_mode,
        checked_count,
        checked,
        checked_ids,
    });
    SavedState::new(Arc::new(ListSavedState { base, value })).rooted()
}

impl ListView {
    pub(super) unsafe fn save_list_state(&self) -> Result<Option<SavedStateLease>> {
        self.dismiss_filter_popup()?;
        let view = self.base.view();
        let parent = view.on_save_instance_state_super()?;
        let base = BaseSavedState::new(parent.as_ref())?;
        let pending = self.state().pending_sync.clone();
        let value = match pending {
            Some(value) => value,
            None => Arc::new(self.list_state_snapshot()?),
        };
        SavedState::new(Arc::new(ListSavedState { base, value }))
            .rooted()
            .map(Some)
    }

    fn list_state_snapshot(&self) -> Result<Snapshot> {
        let selected_id = self.base.selected_item_id();
        let height = self.base.view().height();
        let first = self.base.first_visible_position();
        let count = self.base.count();
        let mut first_id = i64::from(INVALID_POSITION);
        let (position, top) = if selected_id >= 0 {
            (
                self.base.selected_item_position(),
                self.state().selected_top,
            )
        } else if first > 0 && count > 0 && self.base.group().child_count() > 0 {
            let top = self.child_bounds(0)?[1];
            let position = first.min(count - 1);
            first_id = self.binding.required_adapter()?.item_id(position)?;
            (position, top)
        } else {
            (0, 0)
        };
        let filter = if self.has_text_filter() {
            self.current_filter_text()?.map(|text| text.text().to_utf16()).transpose()?
        } else {
            None
        };
        let mode_active = self.has_active_choice_mode();
        let (in_action_mode, checked_count, checked, checked_ids) = {
            let choices = self.binding.choices();
            (
                mode_active && choices.mode == super::choice::MULTIPLE_MODAL,
                choices.checked_count,
                choices.checked.clone(),
                choices.checked_ids.clone(),
            )
        };
        let checked = checked
            .map(|states| states.fields().try_clone().map(CheckedPositions::new))
            .transpose()?;
        let checked_ids = if let Some(ids) = checked_ids {
            let ids = lock(&ids);
            let mut copy = Vec::new();
            copy.try_reserve_exact(ids.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            copy.extend_from_slice(&ids);
            Some(Arc::new(Mutex::new(copy)))
        } else {
            None
        };
        Ok(Snapshot {
            selected_id,
            first_id,
            top,
            position,
            height,
            filter,
            in_action_mode,
            checked_count,
            checked,
            checked_ids,
        })
    }

    pub(super) unsafe fn restore_list_state(&self, state: Option<&SavedStateLease>) -> Result<()> {
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fields = state
            .abs_list_view_saved_state()
            .and_then(|value| value.downcast_ref::<ListSavedState>())
            .ok_or_else(|| {
                native_throwable_sdk::class_cast_message(Some(
                    &format!("{} cannot be cast to {CLASS}", state.class_name())
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            })?;
        let parent = fields
            .base
            .abs_saved_state()
            .super_state()
            .map(SavedState::rooted)
            .transpose()?;
        unsafe {
            self.base
                .view()
                .on_restore_instance_state_super(self, parent.as_ref())?
        };
        let value = &fields.value;
        {
            let mut base = self.base.state();
            base.data_changed = true;
            base.sync_height = i64::from(value.height);
        }
        if value.selected_id >= 0 {
            self.record_restored_position(value, SyncMode::SelectedPosition, value.selected_id);
        } else if value.first_id >= 0 {
            self.base
                .set_selected_position_int(self, INVALID_POSITION)?;
            self.base
                .set_next_selected_position_int(self, INVALID_POSITION)?;
            self.state().selector_position = INVALID_POSITION;
            self.record_restored_position(value, SyncMode::FirstPosition, value.first_id);
        }
        unsafe { self.set_filter_text(value.filter.as_deref())? };
        let (modal, retired) = {
            let mut choices = self.binding.choices();
            let prior_checked = value.checked.as_ref().and_then(|checked| choices.checked.replace(checked.clone()));
            let prior_ids = value.checked_ids.as_ref().and_then(|ids| choices.checked_ids.replace(ids.clone()));
            choices.checked_count = value.checked_count;
            (choices.mode == super::choice::MULTIPLE_MODAL, (prior_checked, prior_ids))
        };
        drop(retired);
        if value.in_action_mode && modal && self.has_choice_mode_wrapper() {
            let _ = self.start_choice_action_mode()?;
        }
        self.base.view().request_layout()
    }

    fn record_restored_position(&self, value: &Arc<Snapshot>, mode: SyncMode, id: i64) {
        self.state().pending_sync = Some(value.clone());
        let mut base = self.base.state();
        base.need_sync = true;
        base.sync_row_id = id;
        base.sync_position = value.position;
        base.specific_top = value.top;
        base.sync_mode = mode;
    }
}
