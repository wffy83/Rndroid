// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original PhoneWindow hierarchy save/restore. View state, Bundle storage and
//! concrete Parcelable creators remain in their own original owners.
use super::{PhoneWindow, CallbackFailure};
use crate::native_abs_saved_state::{SavedStateCreator, SavedStateLease};
use crate::native_bundle_object::BundleReference;
use crate::native_view::{HierarchyState, ViewReference};
use std::sync::{Arc, Mutex};

const VIEWS: &str = "android:views";
const FOCUSED: &str = "android:focusedViewId";
const PANELS: &str = "android:Panels";
const ACTION_BAR: &str = "android:ActionBar";

struct WindowHierarchyCreators;
impl SavedStateCreator for WindowHierarchyCreators {
    fn create(&self, class: &[u16], source: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<SavedStateLease, CallbackFailure> {
        // Original concrete owners construct their own bodies; this window
        // supplies only the currently admitted class-loader selection.
        if class.iter().copied().eq("android.view.AbsSavedState$1".encode_utf16()) {
            crate::native_abs_saved_state::create_empty(Some(source), self)
        } else if class.iter().copied().eq("android.view.View$BaseSavedState".encode_utf16()) {
            crate::native_view::BaseSavedState::create_from_parcel(Some(source), self)
        } else if class.iter().copied().eq("android.widget.ProgressBar$SavedState".encode_utf16()) {
            crate::native_progress_bar::create_saved_state_from_parcel(Some(source), self)
        } else if class.iter().copied().eq("android.widget.TextView$SavedState".encode_utf16()) {
            crate::native_text_view::create_saved_state_from_parcel(Some(source), self)
        } else if class.iter().copied().eq("android.widget.AbsListView$SavedState".encode_utf16()) {
            crate::native_adapter::list_view::saved_state::create_from_parcel(Some(source), self)
        } else if class.iter().copied().eq("android.widget.AbsSpinner$SavedState".encode_utf16()) {
            crate::native_adapter::abs_spinner::saved_state::create_from_parcel(source, self, false)
        } else if class.iter().copied().eq("android.widget.Spinner$SavedState".encode_utf16()) {
            crate::native_adapter::abs_spinner::saved_state::create_from_parcel(source, self, true)
        } else if class.iter().copied().eq("android.widget.CompoundButton$SavedState".encode_utf16()) {
            use crate::native_button::checked_state::{create_from_parcel, Widget};
            create_from_parcel(Widget::CompoundButton, Some(source), self)
        } else if class.iter().copied().eq("android.widget.CheckedTextView$SavedState".encode_utf16()) {
            use crate::native_button::checked_state::{create_from_parcel, Widget};
            create_from_parcel(Widget::CheckedTextView, Some(source), self)
        } else if class.iter().copied().eq("android.widget.ScrollView$SavedState".encode_utf16()) {
            crate::native_scroll_view::saved_state::create_from_parcel(Some(source), self)
        } else if class.iter().copied().eq("android.widget.ActionMenuPresenter$SavedState".encode_utf16()) {
            crate::native_toolbar::action_menu::create_presenter_state(source)
        } else if class == crate::native_view::declaration_name!("android.os.Bundle") {
            crate::native_menu::list_presenter::read_state(source)
        } else if class.iter().copied().eq(crate::native_menu::icon_saved_state::CLASS.encode_utf16()) {
            crate::native_menu::icon_saved_state::create_from_parcel(source, self)
        } else if class == crate::native_view::declaration_name!("android.widget.Toolbar$SavedState") {
            crate::native_toolbar::saved_state::create_from_parcel(source, self)
        } else if class.iter().copied().eq(super::panel_saved_state::CLASS.encode_utf16()) {
            super::panel_saved_state::create_from_parcel(source)
        } else {
            Err(super::window_unpaired("Window hierarchy concrete Parcelable creator is not paired"))
        }
    }
}
static CREATORS: WindowHierarchyCreators = WindowHierarchyCreators;

impl PhoneWindow {
    /// Actual supported hierarchy Parcelable creators. This stateless adapter
    /// only calls each original concrete owner; it contains no creator registry.
    pub fn saved_state_creator() -> &'static dyn SavedStateCreator { &CREATORS }

    fn hierarchy_content_parent(&self) -> Result<ViewReference, CallbackFailure> {
        let content = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_parent.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        content.view().reference()
    }

    /// Original saveHierarchyState: new Bundle, conditional actual content,
    /// then same SparseArray, focused ID, panels and optional action-bar state.
    /// # Safety
    /// Same complete PhoneWindow/component and hierarchy on their main owner.
    pub unsafe fn save_hierarchy_state(&self) -> Result<BundleReference, CallbackFailure> {
        let output = BundleReference::new();
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_parent.is_none() {
            return Ok(output);
        }
        let states: HierarchyState = Arc::new(Mutex::new(crate::native_sparse_array::SparseArray::new()));
        let parent = self.hierarchy_content_parent()?;
        let dispatched = (|| parent.allocation()?.dispatch_save_instance_state(Some(&states)))();
        dispatched?;
        output.put_sparse_saved_states(Some(VIEWS), Some(states))?;
        // Java re-reads mContentParent after the virtual hierarchy traversal.
        if let Some(focused) = self.hierarchy_content_parent()?.find_focus()? {
            if focused.allocation()?.get_id()? != -1 {
                output.put_int(Some(FOCUSED), focused.allocation()?.get_id()?)?;
            }
        }
        let panels = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).panels.clone();
        if let Some(panels) = panels {
            let mut states = crate::native_sparse_array::SparseArray::new();
            for (feature, panel) in panels.into_iter().enumerate().rev() {
                if let Some(panel) = panel {
                    drop(states.put(feature as i32, panel.save()?)?);
                }
            }
            if states.size() != 0 {
                output.put_sparse_saved_states(Some(PANELS), Some(Arc::new(Mutex::new(states))))?;
            }
        }
        if let Some(toolbar) = self.decor_toolbar()? {
            let states = Arc::new(Mutex::new(crate::native_sparse_array::SparseArray::new()));
            unsafe { toolbar.save_toolbar(&states)?; }
            output.put_sparse_saved_states(Some(ACTION_BAR), Some(states))?;
        }
        Ok(output)
    }

    /// Original restore into the existing hierarchy with the same Bundle/map
    /// and nullable SparseArray. No installDecor or new content tree is introduced.
    /// # Safety
    /// Same complete PhoneWindow/source, original main owner and input Bundle.
    pub unsafe fn restore_hierarchy_state(&self, saved: &BundleReference) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_parent.is_none() {
            return Ok(());
        }
        if let Some(states) = saved.get_sparse_saved_states(VIEWS, Self::saved_state_creator())? {
            let parent = self.hierarchy_content_parent()?;
            let dispatched = (|| parent.allocation()?.dispatch_restore_instance_state(Some(&states)))();
            dispatched?;
        }
        let focused_id = saved.get_int(FOCUSED, -1)?;
        if focused_id != -1 {
            let parent = self.hierarchy_content_parent()?;
            let found = parent.find_view_by_id(focused_id);
            if let Some(focused) = found? {
                let requested = (|| focused.allocation()?.request_focus(130, None))();
                requested?;
            } else {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "PhoneWindow",
                    &format!("Previously focused view reported id {focused_id} during save, but can't be found during restore."));
            }
        }
        if let Some(panels) = saved.get_sparse_saved_states(PANELS, Self::saved_state_creator())? {
            let count = panels.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size();
            for index in (0..count).rev() {
                let feature = panels.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .key_at(index as i32)?;
                let Some(panel) = self.panel(feature)? else { continue; };
                let state = panels.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(feature);
                panel.restore(state.as_ref())?;
                self.invalidate_panel(feature)?;
            }
        }
        if let Some(toolbar) = self.decor_toolbar()? {
            if let Some(states) = saved.get_sparse_saved_states(ACTION_BAR, Self::saved_state_creator())? {
                self.do_pending_panel_invalidation()?;
                unsafe { toolbar.restore_toolbar(&states)?; }
                self.schedule_decor_menu_restore()?;
            } else {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "PhoneWindow",
                    "Missing saved instance states for action bar views! State will not be restored.");
            }
        }
        Ok(())
    }
}
