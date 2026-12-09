// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! ListView's fixed rows, setAdapter, and the inherited AbsListView observer
//! lifetime. The concrete widget provides its layout and window callbacks.

use super::{
    array_adapter::ArrayAdapter,
    header_view::{check_fixed_row, FixedRow, FixedRowHost, FixedViews, HeaderViewListAdapter},
    recycle_bin::{RecycleBin, RecycleOwner},
    view::{AdapterDataSetObserver, INVALID_POSITION},
    AdapterItem, ListAdapter, Result,
};
use crate::{
    native_database_observable::DataSetObserver,
    native_sparse_boolean_array::Object as CheckedPositions,
    native_system_resources,
    native_view::{object_owner::check_ui_owner, ViewBinding, ViewContext, ViewReference},
};
use native_system_resources_client::ThemedTypedArray;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const CHOICE_MODE_NONE: i32 = 0;

pub(super) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Existing virtual operations of the same concrete list allocation. This
/// retains no owner or hierarchy and never builds a fallback ViewGroup.
pub(super) trait ListViewOwner: RecycleOwner + Sized {
    fn reset_abs_list_after_children_removed(&self) -> Result<()>;
    fn stack_from_bottom(&self) -> bool;
    fn on_list_adapter_replaced(&self);

    fn wrap_header_list_adapter(
        &self,
        headers: FixedViews,
        footers: FixedViews,
        adapter: Option<Arc<dyn ListAdapter>>,
    ) -> Result<Arc<HeaderViewListAdapter>> {
        HeaderViewListAdapter::new(headers, footers, adapter).map(Arc::new)
    }
}

#[derive(Default)]
pub(super) struct Choices {
    pub(super) mode: i32,
    pub(super) checked_count: i32,
    // Public getCheckedItemPositions returns this exact mutable array.
    pub(super) checked: Option<Arc<CheckedPositions>>,
    // Sorted by adapter ID. After restoration the list and SavedState can
    // retain the same entries. The lock never spans an adapter callback.
    pub(super) checked_ids: Option<CheckedIds>,
}

pub(super) type CheckedIds = Arc<Mutex<Vec<(i64, i32)>>>;

pub(super) fn set_checked_id(ids: &mut Vec<(i64, i32)>, id: i64, position: Option<i32>) -> Result<()> {
    match (ids.binary_search_by_key(&id, |entry| entry.0), position) {
        (Ok(index), Some(position)) => ids[index].1 = position,
        (Ok(index), None) => { ids.remove(index); }
        (Err(index), Some(position)) => {
            ids.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            ids.insert(index, (id, position));
        }
        (Err(_), None) => {}
    }
    Ok(())
}

struct Fields<O: ListViewOwner> {
    /// Adapter / retained / provides original rows / adapter replacement or widget release.
    adapter: Option<Arc<dyn ListAdapter>>,
    /// Kept only as long as this installation of an externally supplied wrapper.
    fixed_rows_host: Option<Arc<FixedRowHost>>,
    /// Observer / retained by this field and original adapter registration / replacement,
    /// window exit or final release. The observer's owner reference is weak.
    observer: Option<Arc<AdapterDataSetObserver<O>>>,
    are_all_items_selectable: bool,
    adapter_has_stable_ids: bool,
}

pub(super) struct ListBinding<O: ListViewOwner> {
    fields: Mutex<Fields<O>>,
    /// Shared original header records / inward / used by the adapter / removal or final release.
    headers: FixedViews,
    /// Shared original footer records / inward / used by the adapter / removal or final release.
    footers: FixedViews,
    choices: Mutex<Choices>,
    /// Original AbsListView row recycler / owns row members / rebind, clear or final release.
    recycler: RecycleBin,
}

impl<O: ListViewOwner> Drop for ListBinding<O> {
    fn drop(&mut self) {
        // An adapter can outlive a list whose first attachment failed. That
        // list never reaches the usual window-detach unregistration.
        let fields = self.fields.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let (Some(adapter), Some(observer)) = (&fields.adapter, fields.observer.take()) {
            let observer: Arc<dyn DataSetObserver> = observer;
            let _ = adapter.unregister_data_set_observer(Some(&observer));
        }
    }
}

impl<O: ListViewOwner> ListBinding<O> {
    pub(super) fn new() -> Self {
        Self {
            fields: Mutex::new(Fields {
                adapter: None,
                fixed_rows_host: None,
                observer: None,
                are_all_items_selectable: true,
                adapter_has_stable_ids: false,
            }),
            headers: FixedViews::default(),
            footers: FixedViews::default(),
            choices: Mutex::new(Choices::default()),
            recycler: RecycleBin::default(),
        }
    }

    pub(super) fn adapter(&self) -> Option<Arc<dyn ListAdapter>> {
        lock(&self.fields).adapter.clone()
    }

    pub(super) fn has_adapter(&self) -> bool {
        lock(&self.fields).adapter.is_some()
    }

    pub(super) fn recycler(&self) -> &RecycleBin {
        &self.recycler
    }

    pub(super) fn adapter_has_stable_ids(&self) -> bool {
        lock(&self.fields).adapter_has_stable_ids
    }

    pub(super) fn choices(&self) -> MutexGuard<'_, Choices> {
        lock(&self.choices)
    }

    pub(super) fn header_views_count(&self) -> i32 {
        self.headers.count()
    }

    pub(super) fn footer_views_count(&self) -> i32 {
        self.footers.count()
    }

    pub(super) fn find_in_fixed_rows<T>(
        &self, skip: Option<&ViewReference>, mut find: impl FnMut(&ViewReference) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        for rows in [&self.headers, &self.footers] {
            // The caller has already searched mounted children. Capture the size
            // of this list, and select each actual row only as it is reached.
            for index in 0..rows.count() {
                let row = rows.view(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let view = row.inherited_view();
                if view.is_root_namespace() || skip.is_some_and(|skip| Arc::ptr_eq(skip.view(), view)) {
                    continue;
                }
                if let Some(found) = find(&row.rooted()?)? {
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    pub(super) fn add_header_view(
        &self,
        owner: &Arc<O>,
        child: Option<&ViewReference>,
        data: Option<AdapterItem>,
        selectable: bool,
    ) -> Result<()> {
        self.add_fixed_view(owner, &self.headers, child, data, selectable)
    }

    pub(super) fn add_footer_view(
        &self,
        owner: &Arc<O>,
        child: Option<&ViewReference>,
        data: Option<AdapterItem>,
        selectable: bool,
    ) -> Result<()> {
        self.add_fixed_view(owner, &self.footers, child, data, selectable)
    }

    fn add_fixed_view(
        &self,
        owner: &Arc<O>,
        rows: &FixedViews,
        child: Option<&ViewReference>,
        data: Option<AdapterItem>,
        selectable: bool,
    ) -> Result<()> {
        let view = owner.adapter_view();
        check_ui_owner(view.view())?;
        let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        check_fixed_row(view.view(), child.view())?;
        if let Some(parent) = child.view().parent()? {
            let ours = parent
                .inherited_group()
                .is_some_and(|parent| Arc::ptr_eq(&parent, view.group()));
            if !ours
                && crate::native_log_output::is_loggable("ListView", crate::native_log_output::WARN)
            {
                crate::native_log_output::warning(
                    crate::native_log_output::MAIN, "ListView",
                    "The specified child already has a parent. You must call removeView() on the child's parent first.",
                );
            }
        }

        rows.push(FixedRow {
            view: Some(ViewBinding::from_allocation(&child.allocation()?)),
            data,
            selectable,
        })?;
        lock(&self.fields).are_all_items_selectable &= selectable;

        if let Some(adapter) = self.adapter() {
            if adapter.header_view_adapter().is_none() {
                let wrapped = owner.wrap_header_list_adapter(
                    self.headers.clone(),
                    self.footers.clone(),
                    Some(adapter),
                )?;
                self.replace_adapter(owner.as_ref(), Some(wrapped), None);
            }
            if let Some(observer) = self.observer() {
                observer.on_changed()?;
            }
        }
        Ok(())
    }

    pub(super) fn remove_header_view(
        &self,
        owner: &O,
        child: Option<&ViewReference>,
    ) -> Result<bool> {
        self.remove_fixed_view(owner, child, true)
    }

    pub(super) fn remove_footer_view(
        &self,
        owner: &O,
        child: Option<&ViewReference>,
    ) -> Result<bool> {
        self.remove_fixed_view(owner, child, false)
    }

    fn remove_fixed_view(
        &self,
        owner: &O,
        child: Option<&ViewReference>,
        header: bool,
    ) -> Result<bool> {
        check_ui_owner(owner.adapter_view().view())?;
        let rows = if header { &self.headers } else { &self.footers };
        if rows.count() == 0 {
            return Ok(false);
        }
        let mut removed = false;
        if let Some(adapter) = self.adapter() {
            let adapter = adapter
                .header_view_adapter()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            removed = if header {
                adapter.remove_header(child)?
            } else {
                adapter.remove_footer(child)?
            };
            if removed {
                if let Some(observer) = self.observer() {
                    observer.on_changed()?;
                }
            }
        }
        // ListView also searches its fixed-info list after the wrapper returns.
        // This is significant with distinct wrapper lists or duplicate views.
        rows.remove(child)?;
        Ok(removed)
    }

    /// Original ListView constructor's entries branch. The supplied array is
    /// from ListView's own style and has the original compiled entry index.
    ///
    /// The same Context/component and resource array stay live on this owner.
    pub(super) unsafe fn set_xml_entries(
        &self,
        owner: &Arc<O>,
        context: &Arc<dyn ViewContext>,
        attributes: &ThemedTypedArray,
        entries_index: usize,
        simple_list_item: u32,
    ) -> Result<()> {
        if let Some(entries) =
            native_system_resources::styled_text_array(attributes, entries_index)?
        {
            let adapter = unsafe {
                ArrayAdapter::from_texts(context.clone(), simple_list_item, entries, false)?
            };
            self.set_adapter(owner, Some(adapter))?;
        }
        Ok(())
    }

    pub(super) fn set_adapter(
        &self,
        owner: &Arc<O>,
        incoming: Option<Arc<dyn ListAdapter>>,
    ) -> Result<()> {
        let base = owner.adapter_view();
        check_ui_owner(base.view())?;
        // Validate fixed rows before unregistering the old observer. The pending
        // installation also protects shared lists through any reset callbacks.
        let fixed_rows_host = incoming.as_deref().and_then(ListAdapter::header_view_adapter)
            .map(|wrapper| wrapper.bind_fixed_rows(base.view())).transpose()?;
        // Reset and adapter callbacks can fail after the old registration is
        // gone. Do not leave its saved state associated with the next adapter.
        self.unregister_observer()?;

        self.reset_list(owner.as_ref())?;
        self.recycler.clear(base.group())?;

        let adapter = if self.headers.count() > 0 || self.footers.count() > 0 {
            Some(owner.wrap_header_list_adapter(
                self.headers.clone(),
                self.footers.clone(),
                incoming.clone(),
            )? as Arc<dyn ListAdapter>)
        } else {
            incoming.clone()
        };
        // Row detachment can reenter setAdapter and install a registration.
        // Retire that registration before replacing the current adapter.
        self.unregister_observer()?;
        self.replace_adapter(owner.as_ref(), adapter, fixed_rows_host);
        base.state().clear_old_selection();

        // AbsListView.setAdapter receives the incoming argument but evaluates
        // hasStableIds on the installed (possibly wrapped) adapter.
        if incoming.is_some() {
            let installed = self.required_adapter()?;
            let stable = installed.has_stable_ids()?;
            lock(&self.fields).adapter_has_stable_ids = stable;
            let mut choices = self.choices();
            if choices.mode != CHOICE_MODE_NONE && stable && choices.checked_ids.is_none() {
                choices.checked_ids = Some(CheckedIds::default());
            }
        }
        self.clear_choices();

        if let Some(adapter) = self.adapter() {
            let selectable = adapter.are_all_items_enabled()?;
            lock(&self.fields).are_all_items_selectable = selectable;
            {
                let mut state = base.state();
                state.old_item_count = state.item_count;
            }
            let count = self.required_adapter()?.count()?;
            base.state().item_count = count;
            // The same checked hierarchy owner contains this AdapterView allocation.
            unsafe {
                base.check_focus(owner.as_ref())?;
            }
            self.register_observer(owner)?;
            let types = self.required_adapter()?.view_type_count()?;
            self.recycler.set_view_type_count(types)?;

            let position = if owner.stack_from_bottom() {
                let count = base.state().item_count;
                self.look_for_selectable_position(owner.as_ref(), count.wrapping_sub(1), false)?
            } else {
                self.look_for_selectable_position(owner.as_ref(), 0, true)?
            };
            base.set_selected_position_int(owner.as_ref(), position)?;
            base.set_next_selected_position_int(owner.as_ref(), position)?;
            let empty = base.state().item_count == 0;
            if empty {
                unsafe {
                    base.check_selection_changed(owner)?;
                }
            }
        } else {
            lock(&self.fields).are_all_items_selectable = true;
            unsafe {
                base.check_focus(owner.as_ref())?;
                base.check_selection_changed(owner)?;
            }
        }
        base.view().request_layout()
    }

    pub(super) fn reset_list(&self, owner: &O) -> Result<()> {
        let base = owner.adapter_view();
        check_ui_owner(base.view())?;
        self.clear_recycled_state(owner, &self.headers)?;
        self.clear_recycled_state(owner, &self.footers)?;
        let mut detaching_fixed = Vec::new();
        self.capture_detaching_fixed_views(owner, 0..base.group().child_count(), &mut detaching_fixed)?;
        for row in detaching_fixed {
            if let Some(params) = row.inherited_view().layout_params() {
                super::list_layout_params::ListLayoutParams::checked(&params)?
                    .fields().recycled_header_footer = false;
            }
        }
        let reference = base.view().reference()?;
        // The receiver is the same complete ViewGroup on the checked owner.
        unsafe {
            base.group().remove_all_views_in_layout(Some(&reference))?;
        }
        owner.reset_abs_list_after_children_removed()
    }

    pub(super) fn look_for_selectable_position(
        &self,
        owner: &O,
        mut position: i32,
        look_down: bool,
    ) -> Result<i32> {
        let Some(adapter) = self.adapter() else {
            return Ok(INVALID_POSITION);
        };
        if owner.is_in_touch_mode()? {
            return Ok(INVALID_POSITION);
        }
        let count = adapter.count()?;
        if !lock(&self.fields).are_all_items_selectable {
            if look_down {
                position = position.max(0);
                while position < count && !adapter.is_enabled(position)? {
                    position = position.wrapping_add(1);
                }
            } else {
                position = position.min(count.wrapping_sub(1));
                while position >= 0 && !adapter.is_enabled(position)? {
                    position = position.wrapping_sub(1);
                }
            }
        }
        Ok(if position < 0 || position >= count {
            INVALID_POSITION
        } else {
            position
        })
    }

    /// AbsListView's observer restoration after its superclass and tree
    /// observer registration; refresh the count missed while detached.
    pub(super) fn attach_adapter_observer(&self, owner: &Arc<O>) -> Result<()> {
        let base = owner.adapter_view();
        check_ui_owner(base.view())?;
        let needs_observer = {
            let fields = lock(&self.fields);
            fields.adapter.is_some() && fields.observer.is_none()
        };
        if needs_observer {
            self.register_observer(owner)?;
            {
                let mut state = base.state();
                state.data_changed = true;
                state.old_item_count = state.item_count;
            }
            let count = self.required_adapter()?.count()?;
            base.state().item_count = count;
        }
        Ok(())
    }

    /// AbsListView's observer cancellation after recycler and tree observers.
    pub(super) fn detach_adapter_observer(&self, owner: &O) -> Result<()> {
        check_ui_owner(owner.adapter_view().view())?;
        self.unregister_observer()
    }

    fn unregister_observer(&self) -> Result<()> {
        let (adapter, observer) = {
            let fields = lock(&self.fields);
            let Some(observer) = &fields.observer else { return Ok(()); };
            (fields.adapter.clone(), observer.clone())
        };
        if let Some(adapter) = adapter {
            let observer: Arc<dyn DataSetObserver> = observer;
            adapter.unregister_data_set_observer(Some(&observer))?;
        }
        let retired = lock(&self.fields).observer.take();
        drop(retired);
        Ok(())
    }

    fn register_observer(&self, owner: &Arc<O>) -> Result<()> {
        if self.observer().is_some() {
            // getCount or checkFocus can already have installed the current adapter.
            return Ok(());
        }
        let observer =
            AdapterDataSetObserver::new(owner, "android.widget.AbsListView$AdapterDataSetObserver");
        let registered: Arc<dyn DataSetObserver> = observer.clone();
        self.required_adapter()?
            .register_data_set_observer(Some(&registered))?;
        lock(&self.fields).observer = Some(observer);
        Ok(())
    }

    fn observer(&self) -> Option<Arc<AdapterDataSetObserver<O>>> {
        lock(&self.fields).observer.clone()
    }

    pub(super) fn clear_observer_saved_state(&self) -> Result<()> {
        let observer = self.observer().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        observer.clear_saved_state();
        Ok(())
    }

    pub(super) fn required_adapter(&self) -> Result<Arc<dyn ListAdapter>> {
        self.adapter()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn is_fixed_view(&self, child: &ViewReference) -> bool {
        self.headers.contains(child) || self.footers.contains(child)
    }

    /// Retain the actual fixed children being removed in this pass. Their
    /// adapter records can disappear before the child is detached.
    pub(super) fn capture_detaching_fixed_views(
        &self,
        owner: &O,
        range: std::ops::Range<usize>,
        pending: &mut Vec<ViewBinding>,
    ) -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        let (children, _) = owner.adapter_view().group().rooted_child_array()?;
        for index in range {
            children.with_optional_child(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(params) = child.inherited_view().layout_params() {
                    let params = super::list_layout_params::ListLayoutParams::checked(&params)?;
                    if params.fields().view_type == super::HEADER_OR_FOOTER_VIEW_TYPE {
                        pending.push(ViewBinding::from_allocation(child));
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub(super) fn finish_detaching_fixed_views(
        &self,
        owner: &O,
        pending: Vec<ViewBinding>,
    ) -> Result<()> {
        if pending.is_empty() {
            return Ok(());
        }
        let group = owner.adapter_view().group();
        let source = group.view().reference()?;
        let mut result = Ok(());
        for row in pending.iter().rev() {
            result = result.and(Self::finish_fixed_view(group, &source, row));
        }
        result
    }

    /// Visit the current ListView-owned records in the original order.
    pub(super) fn remove_unused_fixed_views(
        &self,
        owner: &O,
        source: &ViewReference,
    ) -> Result<()> {
        let group = owner.adapter_view().group();
        for rows in [&self.headers, &self.footers] {
            for index in (0..rows.count()).rev() {
                let child = rows.view(index)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                Self::finish_fixed_view(group, source, &child)?;
            }
        }
        Ok(())
    }

    fn finish_fixed_view(group: &crate::native_view::ViewGroup, source: &ViewReference,
        row: &ViewBinding) -> Result<()> {
        let view = row.inherited_view();
        let Some(params) = view.layout_params() else { return Ok(()); };
        let params = super::list_layout_params::ListLayoutParams::checked(&params)?;
        if view.parent()?.is_none() && params.fields().recycled_header_footer {
            let child = row.rooted()?;
            // List layout keeps the same parent, row and owner through final detach.
            unsafe {
                group.remove_detached_view(child.allocation()?, false, Some(source), Some(&child))?;
            }
            params.fields().recycled_header_footer = false;
        }
        Ok(())
    }

    fn replace_adapter(&self, owner: &O, adapter: Option<Arc<dyn ListAdapter>>,
        fixed_rows_host: Option<Arc<FixedRowHost>>) {
        let (retired, retired_host) = {
            let mut fields = lock(&self.fields);
            (
                std::mem::replace(&mut fields.adapter, adapter),
                std::mem::replace(&mut fields.fixed_rows_host, fixed_rows_host),
            )
        };
        drop(retired_host);
        owner.on_list_adapter_replaced();
        drop(retired);
    }

    pub(super) fn clear_choices(&self) {
        let mut choices = self.choices();
        if let Some(states) = &choices.checked {
            states.fields().clear();
        }
        if let Some(ids) = &choices.checked_ids {
            lock(ids).clear();
        }
        choices.checked_count = 0;
    }

    fn clear_recycled_state(&self, owner: &O, views: &FixedViews) -> Result<()> {
        let count = views.count();
        for index in 0..count {
            let child = views.view(index)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(params) = child.inherited_view().layout_params() {
                if owner.check_row_layout_params(&params) {
                    super::list_layout_params::ListLayoutParams::checked(&params)?
                        .fields()
                        .recycled_header_footer = false;
                }
            }
        }
        Ok(())
    }

}
