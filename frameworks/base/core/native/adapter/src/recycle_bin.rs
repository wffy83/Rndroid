// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView.RecycleBin. ListView and the other AbsListView subclasses use
//! this same recycler on their original hierarchy thread.

use super::{
    list_layout_params::{ListLayoutParams, MATCH_PARENT, WRAP_CONTENT},
    view::AdapterViewOwner,
    ListAdapter, Result, HEADER_OR_FOOTER_VIEW_TYPE,
};
use crate::{
    native_trace_client::{trace_begin, trace_end, TRACE_TAG_VIEW},
    native_view::{
        object_owner::check_ui_owner, AttachInfo, LayoutParamsObject, View, ViewBinding, ViewGroup,
        ViewLayoutParamsReference, ViewReference,
    },
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Scrap = Mutex<Vec<ViewBinding>>;
// Sparse tables are traversed in key order and may be mutated by detach
// callbacks. Keep the ordered entries directly addressable by their index.
type Transient<K> = Arc<Mutex<Vec<(K, ViewBinding)>>>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The original recycler operations that access the enclosing list's live state.
pub(super) trait RecycleOwner: AdapterViewOwner<Adapter = dyn ListAdapter> {
    fn adapter_has_stable_ids(&self) -> bool;
    fn cache_color_hint(&self) -> i32;
    fn set_list_item_accessibility_delegate(&self, child: &ViewReference) -> Result<()>;
    fn report_active_views_to_content_capture_if_needed(&self, child_count: usize) -> Result<()>;

    fn generate_default_row_layout_params(&self) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(ListLayoutParams::new(MATCH_PARENT, WRAP_CONTENT)))
    }

    fn copy_row_layout_params(
        &self,
        source: &ViewLayoutParamsReference,
    ) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(ListLayoutParams::copy_of(source)))
    }

    fn check_row_layout_params(&self, source: &ViewLayoutParamsReference) -> bool {
        source
            .group_parameters()
            .is_some_and(|params| params.list_layout().is_some())
    }
}

pub(super) trait RecyclerListener: Send + Sync {
    fn on_moved_to_scrap_heap(&self, view: &ViewReference) -> Result<()>;
}

#[derive(Default)]
struct State {
    first_active_position: i32,
    /// Inward child members / one layout pass / reused or retired by scrapActiveViews.
    active: Arc<Mutex<Vec<Option<ViewBinding>>>>,
    /// Inward child members / one pile per type. An in-flight callback can
    /// replace the adapter while an operation still uses the previous piles.
    scrap: Arc<[Scrap]>,
    /// Inward child members / ineligible for reuse / removeSkippedScrap or owner drop.
    skipped: Vec<ViewBinding>,
    /// Inward transient child members / position identity / retrieval, prune, clear or owner drop.
    transient_by_position: Option<Transient<i32>>,
    /// Inward transient child members / stable adapter identity / retrieval, prune, clear or owner drop.
    transient_by_id: Option<Transient<i64>>,
    /// Original registration / strong / notification when scrapped / replacement or owner drop.
    listener: Option<Arc<dyn RecyclerListener>>,
}

#[derive(Default)]
pub(super) struct RecycleBin(Mutex<State>);

impl RecycleBin {
    pub(super) fn set_listener(&self, listener: Option<Arc<dyn RecyclerListener>>) {
        let retired = std::mem::replace(&mut lock(&self.0).listener, listener);
        drop(retired);
    }

    pub(super) fn listener(&self) -> Option<Arc<dyn RecyclerListener>> {
        lock(&self.0).listener.clone()
    }

    pub(super) fn set_view_type_count(&self, count: i32) -> Result<()> {
        if count < 1 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                crate::native_view::declaration_name!("Can't have a viewTypeCount < 1"),
            )));
        }
        let mut piles = Vec::new();
        piles
            .try_reserve_exact(count as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        piles.resize_with(count as usize, Scrap::default);
        let piles = Arc::from(piles);
        let retired = std::mem::replace(&mut lock(&self.0).scrap, piles);
        drop(retired);
        Ok(())
    }

    pub(super) fn should_recycle_view_type(view_type: i32) -> bool {
        view_type >= 0
    }

    pub(super) fn fill_active_views(
        &self,
        owner: &impl RecycleOwner,
        child_count: usize,
        first_active_position: i32,
    ) -> Result<()> {
        let group = owner.adapter_view().group();
        check_ui_owner(group.view())?;
        let active = {
            let mut state = lock(&self.0);
            let count = lock(&state.active).len();
            if count < child_count {
                let mut active = Vec::with_capacity(child_count);
                active.resize_with(child_count, || None);
                let retired = std::mem::replace(&mut state.active, Arc::new(Mutex::new(active)));
                state.first_active_position = first_active_position;
                let active = state.active.clone();
                drop(state);
                drop(retired);
                active
            } else {
                state.first_active_position = first_active_position;
                state.active.clone()
            }
        };
        for index in 0..child_count {
            group.with_child_at(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let Some(params) = child.inherited_view().layout_params() else {
                    return Ok(());
                };
                let params = ListLayoutParams::checked(&params)?;
                let mut fields = params.fields();
                if fields.view_type != HEADER_OR_FOOTER_VIEW_TYPE {
                    let previous =
                        lock(&active)[index].replace(ViewBinding::from_allocation(child));
                    fields.scrapped_from_position =
                        first_active_position.wrapping_add(index as i32);
                    drop(fields);
                    drop(previous);
                }
                Ok(())
            })?;
        }
        owner.report_active_views_to_content_capture_if_needed(child_count)
    }

    pub(super) fn active_view(&self, position: i32) -> Result<Option<ViewReference>> {
        let member = {
            let state = lock(&self.0);
            let index = position.wrapping_sub(state.first_active_position) as usize;
            let mut active = lock(&state.active);
            active.get_mut(index).and_then(Option::take)
        };
        member.as_ref().map(ViewBinding::rooted).transpose()
    }

    fn transient_state_view(
        &self,
        owner: &impl RecycleOwner,
        position: i32,
    ) -> Result<Option<ViewBinding>> {
        if let Some(adapter) = owner.adapter()? {
            if owner.adapter_has_stable_ids() {
                let by_id = lock(&self.0).transient_by_id.clone();
                if let Some(by_id) = by_id {
                    let id = adapter.item_id(position)?;
                    return Ok(take_transient(&by_id, id));
                }
            }
        }
        let by_position = lock(&self.0).transient_by_position.clone();
        Ok(by_position.and_then(|by_position| take_transient(&by_position, position)))
    }

    fn scrap_view(
        &self,
        owner: &impl RecycleOwner,
        position: i32,
    ) -> Result<Option<ViewReference>> {
        let view_type = adapter(owner)?.item_view_type(position)?;
        if !Self::should_recycle_view_type(view_type) {
            return Ok(None);
        }
        let piles = lock(&self.0).scrap.clone();
        let Some(pile) = select_pile(&piles, view_type) else {
            return Ok(None);
        };
        let size = lock(pile).len();
        let Some(mut selected) = size.checked_sub(1) else { return Ok(None); };
        for index in (0..size).rev() {
            let view = scrap_at(pile, index)?;
            let params = row_params(view.inherited_view())?;
            let row = ListLayoutParams::checked(&params)?;
            if owner.adapter_has_stable_ids() {
                let id = adapter(owner)?.item_id(position)?;
                // getItemId can reenter the list and update this same LayoutParams.
                if id == row.fields().item_id {
                    return scrap_remove(pile, index)?.rooted().map(Some);
                }
            } else if row.fields().scrapped_from_position == position {
                selected = index;
                break;
            }
        }
        let child = scrap_remove(pile, selected)?.rooted()?;
        let attachment = child.view().attach_info();
        if let Err(error) = clear_for_rebind(&child) {
            retire_failed_row(owner.adapter_view().group(), &child, attachment.as_ref());
            return Err(error);
        }
        Ok(Some(child))
    }

    pub(super) fn obtain_view(
        &self,
        owner: &impl RecycleOwner,
        position: i32,
        was_temporarily_detached: &mut bool,
    ) -> Result<ViewReference> {
        let parent = owner.adapter_view().group();
        check_ui_owner(parent.view())?;
        trace_begin(TRACE_TAG_VIEW, Some("obtainView"));
        let obtained = self.obtain_row(owner, position, parent, was_temporarily_detached);
        trace_end(TRACE_TAG_VIEW);
        obtained
    }

    fn obtain_row(
        &self,
        owner: &impl RecycleOwner,
        position: i32,
        parent: &ViewGroup,
        was_temporarily_detached: &mut bool,
    ) -> Result<ViewReference> {
        *was_temporarily_detached = false;
        if let Some(transient) = self.transient_state_view(owner, position)? {
            let child = transient.rooted()?;
            let attachment = child.view().attach_info();
            let rebound = self.rebind_transient_row(owner, position, parent, &child);
            if let Err(error) = rebound {
                retire_failed_row(parent, &child, attachment.as_ref());
                return Err(error);
            }
            *was_temporarily_detached = true;
            return Ok(child);
        }

        let scrap = self.scrap_view(owner, position)?;
        let attachment = scrap.as_ref().and_then(|row| row.view().attach_info());
        let mut consumed = scrap.as_ref();
        let rebound = (|| {
            let child = adapter(owner)?.view(position, scrap.as_ref(), Some(parent))?;
            if let Some(scrap) = scrap.as_ref() {
                if !child.as_ref().is_some_and(|child| child.same_instance(scrap)) {
                    // addScrapView governs this row again, including failures
                    // from a listener notified after inserting it.
                    consumed = None;
                    self.add_scrap_view(owner, scrap, position)?;
                } else if scrap.view().is_temporarily_detached() {
                    *was_temporarily_detached = true;
                    scrap.dispatch_finish_temporary_detach()?;
                }
            }
            let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let cache_color = owner.cache_color_hint();
            if cache_color != 0 {
                child.view().set_drawing_cache_background_color(cache_color);
            }
            if child.view().important_for_accessibility() == 0 {
                // The same hierarchy owner and complete child are live through the setter.
                unsafe { child.view().set_important_for_accessibility(1)? };
            }
            self.set_item_layout_params(owner, &child, position)?;
            owner.set_list_item_accessibility_delegate(&child)?;
            Ok(child)
        })();
        if rebound.is_err() {
            if let Some(consumed) = consumed {
                retire_failed_row(parent, consumed, attachment.as_ref());
            }
        }
        rebound
    }

    fn rebind_transient_row(
        &self,
        owner: &impl RecycleOwner,
        position: i32,
        parent: &ViewGroup,
        child: &ViewReference,
    ) -> Result<()> {
        let params = row_params(child.view())?;
        let view_type = ListLayoutParams::checked(&params)?.fields().view_type;
        if view_type == adapter(owner)?.item_view_type(position)? {
            let updated = adapter(owner)?
                .view(position, Some(child), Some(parent))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !child.same_instance(&updated) {
                self.set_item_layout_params(owner, &updated, position)?;
                self.add_scrap_view(owner, &updated, position)?;
            }
        }
        child.dispatch_finish_temporary_detach()
    }

    fn set_item_layout_params(
        &self,
        owner: &impl RecycleOwner,
        child: &ViewReference,
        position: i32,
    ) -> Result<()> {
        let old = child.view().layout_params();
        let replacement = match &old {
            Some(old) if owner.check_row_layout_params(old) => None,
            Some(old) => Some(owner.copy_row_layout_params(old)?),
            None => Some(owner.generate_default_row_layout_params()?),
        };
        let replacement_group = replacement.clone().map(ViewLayoutParamsReference::Group);
        let current = replacement_group
            .as_ref()
            .or(old.as_ref())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = ListLayoutParams::checked(current)?;
        if owner.adapter_has_stable_ids() {
            let id = adapter(owner)?.item_id(position)?;
            params.fields().item_id = id;
        }
        let view_type = adapter(owner)?.item_view_type(position)?;
        params.fields().view_type = view_type;
        let enabled = adapter(owner)?.is_enabled(position)?;
        params.fields().is_enabled = enabled;
        if let Some(replacement) = replacement {
            child.view().set_layout_params(Some(replacement))?;
        }
        Ok(())
    }

    pub(super) fn add_scrap_view(
        &self,
        owner: &impl RecycleOwner,
        child: &ViewReference,
        position: i32,
    ) -> Result<()> {
        let parent = owner.adapter_view().group();
        check_ui_owner(parent.view())?;
        let attachment = child.view().attach_info();
        match self.publish_scrap_row(owner, child, position, parent) {
            Ok(Some(listener)) => listener.on_moved_to_scrap_heap(child),
            Ok(None) => Ok(()),
            Err(error) => {
                retire_failed_row(parent, child, attachment.as_ref());
                Err(error)
            }
        }
    }

    fn publish_scrap_row(
        &self,
        owner: &impl RecycleOwner,
        child: &ViewReference,
        position: i32,
        parent: &ViewGroup,
    ) -> Result<Option<Arc<dyn RecyclerListener>>> {
        let Some(params) = child.view().layout_params() else {
            return Ok(None);
        };
        let params = ListLayoutParams::checked(&params)?;
        let view_type = {
            let mut fields = params.fields();
            fields.scrapped_from_position = position;
            fields.view_type
        };
        let member = ViewBinding::from_allocation(&child.allocation()?);
        if !Self::should_recycle_view_type(view_type) {
            if view_type != HEADER_OR_FOOTER_VIEW_TYPE {
                lock(&self.0).skipped.push(member);
            }
            return Ok(None);
        }

        child.dispatch_start_temporary_detach()?;
        // The parent and child remain on the checked hierarchy thread.
        unsafe {
            parent.view().notify_accessibility_state_changed(1)?;
        }
        if child.allocation()?.has_transient_state() {
            if owner.adapter()?.is_some() && owner.adapter_has_stable_ids() {
                let id = params.fields().item_id;
                put_transient(&self.transient_id_rows(), id, member)?;
            } else if !owner.adapter_view().state().data_changed {
                put_transient(&self.transient_position_rows(), position, member)?;
            } else {
                clear_for_rebind(child)?;
                lock(&self.0).skipped.push(member);
            }
        } else {
            clear_for_rebind(child)?;
            let state = lock(&self.0);
            let pile = select_pile(&state.scrap, view_type).ok_or_else(|| {
                if state.scrap.is_empty() {
                    native_throwable_sdk::null_pointer_failure()
                } else {
                    bad_index(view_type, state.scrap.len(), true)
                }
            })?;
            lock(pile).push(member);
            return Ok(state.listener.clone());
        }
        Ok(None)
    }

    pub(super) fn scrap_active_views(&self, owner: &impl RecycleOwner) -> Result<()> {
        let parent = owner.adapter_view().group();
        check_ui_owner(parent.view())?;
        let (active, has_listener, single_pile) = {
            let state = lock(&self.0);
            (
                state.active.clone(),
                state.listener.is_some(),
                (state.scrap.len() <= 1).then(|| state.scrap.clone()),
            )
        };
        let count = lock(&active).len();
        for index in (0..count).rev() {
            let child = lock(&active)[index].clone();
            let Some(child) = child else { continue };
            let params = row_params(child.inherited_view())?;
            let params = ListLayoutParams::checked(&params)?;
            let view_type = params.fields().view_type;
            let retired = lock(&active)[index].take();
            drop(retired);
            let reference = child.rooted()?;
            let attachment = reference.view().attach_info();
            let result = (|| -> Result<()> {
                if reference.allocation()?.has_transient_state() {
                    reference.dispatch_start_temporary_detach()?;
                    if let Some(adapter) = owner.adapter()?.filter(|_| owner.adapter_has_stable_ids()) {
                        // The original ID table exists before getItemId can reenter
                        // the recycler to look up a transient row.
                        let rows = self.transient_id_rows();
                        let position = self.active_position(index);
                        put_transient(&rows, adapter.item_id(position)?, child)?;
                    } else if !owner.adapter_view().state().data_changed {
                        put_transient(&self.transient_position_rows(), self.active_position(index), child)?;
                    } else if view_type != HEADER_OR_FOOTER_VIEW_TYPE {
                        remove_detached(parent, &reference)?;
                    }
                } else if !Self::should_recycle_view_type(view_type) {
                    if view_type != HEADER_OR_FOOTER_VIEW_TYPE {
                        remove_detached(parent, &reference)?;
                    }
                } else {
                    let current_piles;
                    let pile = if let Some(single_pile) = &single_pile {
                        single_pile.first().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    } else {
                        current_piles = lock(&self.0).scrap.clone();
                        current_piles
                            .get(view_type as usize)
                            .ok_or_else(|| bad_index(view_type, current_piles.len(), true))?
                    };
                    params.fields().scrapped_from_position = self.active_position(index);
                    remove_detached(parent, &reference)?;
                    lock(pile).push(child);
                    if has_listener {
                        let listener = lock(&self.0)
                            .listener
                            .clone()
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        listener.on_moved_to_scrap_heap(&reference)?;
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                retire_failed_row(parent, &reference, attachment.as_ref());
                return Err(error);
            }
        }
        self.prune_scrap_views(parent)
    }

    // A callback can abort between publishing a row to the heap and actually removing
    // it from the child array. Discard only these duplicate members and the inactive
    // remainder of the aborted layout; detached transient rows still belong to their IDs.
    pub(super) fn recover_failed_pass(&self, parent: &ViewGroup) {
        let has_parent = |row: &ViewBinding| {
            row.inherited_view().parent().is_ok_and(|parent| parent.is_some())
        };
        let (active, piles, positions, ids) = {
            let mut state = lock(&self.0);
            let mut active: Vec<_> = lock(&state.active).iter_mut().filter_map(Option::take).collect();
            active.extend(state.skipped.extract_if(.., |row| has_parent(row)));
            (active, state.scrap.clone(), state.transient_by_position.clone(),
                state.transient_by_id.clone())
        };
        let mut abandoned = active;
        for pile in piles.iter() {
            abandoned.extend(lock(pile).extract_if(.., |row| has_parent(row)));
        }
        if let Some(positions) = positions {
            abandoned.extend(lock(&positions).extract_if(.., |(_, row)| has_parent(row)).map(|(_, row)| row));
        }
        if let Some(ids) = ids {
            abandoned.extend(lock(&ids).extract_if(.., |(_, row)| has_parent(row)).map(|(_, row)| row));
        }
        let attachment = parent.view().attach_info();
        for row in abandoned {
            if let Ok(row) = row.rooted() {
                retire_failed_row(parent, &row, attachment.as_ref());
            }
        }
        let _ = self.remove_skipped_scrap(parent);
        let _ = self.fully_detach_scrap_views(parent);
    }

    pub(super) fn remove_skipped_scrap(&self, parent: &ViewGroup) -> Result<()> {
        check_ui_owner(parent.view())?;
        let count = lock(&self.0).skipped.len();
        for index in 0..count {
            let child = lock(&self.0)
                .skipped
                .get(index)
                .cloned()
                .ok_or_else(|| bad_index(index as i32, count, false))?;
            remove_detached(parent, &child.rooted()?)?;
        }
        let retired = std::mem::take(&mut lock(&self.0).skipped);
        drop(retired);
        Ok(())
    }

    pub(super) fn fully_detach_scrap_views(&self, parent: &ViewGroup) -> Result<()> {
        check_ui_owner(parent.view())?;
        let piles = lock(&self.0).scrap.clone();
        for pile in piles.iter() {
            let count = lock(pile).len();
            for index in (0..count).rev() {
                let child = scrap_at(pile, index)?;
                if child.inherited_view().is_temporarily_detached() {
                    remove_detached(parent, &child.rooted()?)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn clear(&self, parent: &ViewGroup) -> Result<()> {
        check_ui_owner(parent.view())?;
        let piles = lock(&self.0).scrap.clone();
        for pile in piles.iter() {
            let count = lock(pile).len();
            for index in (0..count).rev() {
                remove_detached(parent, &scrap_remove(pile, index)?.rooted()?)?;
            }
        }
        self.clear_transient_state_views(parent)
    }

    pub(super) fn clear_transient_state_views(&self, parent: &ViewGroup) -> Result<()> {
        let positions = lock(&self.0).transient_by_position.clone();
        if let Some(positions) = positions {
            clear_transient(parent, &positions)?;
        }
        let ids = lock(&self.0).transient_by_id.clone();
        if let Some(ids) = ids {
            clear_transient(parent, &ids)?;
        }
        Ok(())
    }

    fn prune_scrap_views(&self, parent: &ViewGroup) -> Result<()> {
        let (max_views, piles) = {
            let state = lock(&self.0);
            let count = lock(&state.active).len();
            (count, state.scrap.clone())
        };
        for pile in piles.iter() {
            loop {
                let recycled = {
                    let mut pile = lock(pile);
                    if pile.len() > max_views {
                        pile.pop()
                    } else {
                        None
                    }
                };
                let Some(recycled) = recycled else { break };
                drop(recycled);
            }
        }
        let positions = lock(&self.0).transient_by_position.clone();
        if let Some(positions) = positions {
            prune_transient(parent, &positions)?;
        }
        let ids = lock(&self.0).transient_by_id.clone();
        if let Some(ids) = ids {
            prune_transient(parent, &ids)?;
        }
        Ok(())
    }

    pub(super) fn mark_children_dirty(&self) -> Result<()> {
        let piles = lock(&self.0).scrap.clone();
        for pile in piles.iter() {
            let count = lock(pile).len();
            for index in 0..count {
                let child = scrap_at(pile, index)?.rooted()?;
                let receiver = child.allocation()?;
                // Invoke the complete row's virtual on the list's hierarchy owner.
                unsafe {
                    receiver.force_layout();
                }
            }
        }
        let positions = lock(&self.0).transient_by_position.clone();
        if let Some(positions) = positions {
            mark_transient_dirty(&positions)?;
        }
        let ids = lock(&self.0).transient_by_id.clone();
        if let Some(ids) = ids {
            mark_transient_dirty(&ids)?;
        }
        Ok(())
    }

    pub(super) fn reclaim_scrap_views(&self, reclaim: &mut dyn FnMut(ViewReference) -> Result<()>) -> Result<()> {
        let piles = lock(&self.0).scrap.clone();
        for pile in piles.iter() {
            let count = lock(pile).len();
            for index in 0..count {
                reclaim(scrap_at(pile, index)?.rooted()?)?;
            }
        }
        Ok(())
    }

    pub(super) fn set_cache_color_hint(&self, color: i32) -> Result<()> {
        let piles = lock(&self.0).scrap.clone();
        for pile in piles.iter() {
            let count = lock(pile).len();
            for index in 0..count {
                scrap_at(pile, index)?
                    .inherited_view()
                    .set_drawing_cache_background_color(color);
            }
        }
        let active = lock(&self.0).active.clone();
        for view in lock(&active).iter().flatten() {
            view.inherited_view()
                .set_drawing_cache_background_color(color);
        }
        Ok(())
    }

    fn active_position(&self, index: usize) -> i32 {
        lock(&self.0)
            .first_active_position
            .wrapping_add(index as i32)
    }

    fn transient_position_rows(&self) -> Transient<i32> {
        lock(&self.0)
            .transient_by_position
            .get_or_insert_with(Transient::default)
            .clone()
    }

    fn transient_id_rows(&self) -> Transient<i64> {
        lock(&self.0)
            .transient_by_id
            .get_or_insert_with(Transient::default)
            .clone()
    }
}

fn put_transient<K: Ord>(transient: &Transient<K>, key: K, child: ViewBinding) -> Result<()> {
    let retired = {
        let mut rows = lock(transient);
        match rows.binary_search_by(|(id, _)| id.cmp(&key)) {
            Ok(index) => Some(std::mem::replace(&mut rows[index].1, child)),
            Err(index) => {
                rows.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                rows.insert(index, (key, child));
                None
            }
        }
    };
    drop(retired);
    Ok(())
}

fn take_transient<K: Ord>(transient: &Transient<K>, key: K) -> Option<ViewBinding> {
    let mut rows = lock(transient);
    let index = rows.binary_search_by(|(id, _)| id.cmp(&key)).ok()?;
    Some(rows.remove(index).1)
}

fn adapter(owner: &impl RecycleOwner) -> Result<Arc<dyn ListAdapter>> {
    owner
        .adapter()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn row_params(view: &View) -> Result<ViewLayoutParamsReference> {
    view.layout_params()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn select_pile(piles: &[Scrap], view_type: i32) -> Option<&Scrap> {
    let index = if piles.len() == 1 {
        0
    } else {
        view_type as usize
    };
    piles.get(index)
}

fn bad_index(index: i32, len: usize, array: bool) -> native_handler_runtime::CallbackFailure {
    let message: Vec<u16> = format!("Index {index} out of bounds for length {len}")
        .encode_utf16()
        .collect();
    if array {
        native_throwable_sdk::array_index_out_of_bounds_message(Some(&message))
    } else {
        native_throwable_sdk::index_out_of_bounds_message(Some(&message))
    }
}

fn scrap_at(pile: &Scrap, index: usize) -> Result<ViewBinding> {
    let pile = lock(pile);
    pile.get(index)
        .cloned()
        .ok_or_else(|| bad_index(index as i32, pile.len(), false))
}

fn scrap_remove(pile: &Scrap, index: usize) -> Result<ViewBinding> {
    let mut pile = lock(pile);
    if index >= pile.len() {
        return Err(bad_index(index as i32, pile.len(), false));
    }
    Ok(pile.remove(index))
}

fn clear_for_rebind(child: &ViewReference) -> Result<()> {
    check_ui_owner(child.view())?;
    // Retain the actual complete child throughout the accessibility checks.
    unsafe {
        child.view().clear_accessibility_focus()?;
    }
    child.clear_recycled_accessibility_delegate()?;
    View::reset_subtree_autofill_ids(child.allocation()?.as_ref())
}

fn remove_detached(parent: &ViewGroup, child: &ViewReference) -> Result<()> {
    child.clear_recycled_accessibility_delegate()?;
    let receiver = child.allocation()?;
    View::reset_subtree_autofill_ids(receiver.as_ref())?;
    let source = parent.view().reference()?;
    // The caller is on the actual hierarchy owner, with both complete sources.
    unsafe { parent.remove_detached_view(receiver, false, Some(&source), Some(child)) }
}

pub(super) fn retire_failed_row(parent: &ViewGroup, child: &ViewReference, original: Option<&Arc<AttachInfo>>) {
    let view = child.view();
    // Callbacks can reparent the row. Only finish a detach still owed to the
    // same window by this recycler operation, and preserve the first error.
    if !original.is_some_and(|original| view.attach_info().is_some_and(|current| Arc::ptr_eq(original, &current))) {
        return;
    }
    match view.parent() {
        Ok(None) => { let _ = remove_detached(parent, child); }
        Ok(Some(_)) if view.is_temporarily_detached()
            && child.allocation().is_ok_and(|receiver| parent.index_of_child(&receiver) >= 0) => {
            let _ = child.dispatch_finish_temporary_detach();
        }
        _ => (),
    }
}

fn transient_at<K>(transient: &Transient<K>, index: usize) -> Option<ViewBinding> {
    lock(transient).get(index).map(|(_, child)| child.clone())
}

fn clear_transient<K>(parent: &ViewGroup, transient: &Transient<K>) -> Result<()> {
    let count = lock(transient).len();
    for index in 0..count {
        let child = transient_at(transient, index)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        remove_detached(parent, &child.rooted()?)?;
    }
    let retired = std::mem::take(&mut *lock(transient));
    drop(retired);
    Ok(())
}

fn prune_transient<K>(parent: &ViewGroup, transient: &Transient<K>) -> Result<()> {
    let mut index = 0;
    while let Some(child) = transient_at(transient, index) {
        let reference = child.rooted()?;
        if reference.allocation()?.has_transient_state() {
            index += 1;
        } else {
            remove_detached(parent, &reference)?;
            // SparseArray.removeAt uses the current index after detach; a
            // callback can replace entries while the old child is being detached.
            let retired = {
                let mut rows = lock(transient);
                (index < rows.len()).then(|| rows.remove(index))
            };
            drop(retired);
        }
    }
    Ok(())
}

fn mark_transient_dirty<K>(transient: &Transient<K>) -> Result<()> {
    let count = lock(transient).len();
    for index in 0..count {
        let child = transient_at(transient, index)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = child.rooted()?;
        // The list's recycler reaches this child on its original hierarchy owner.
        unsafe {
            reference.allocation()?.force_layout();
        }
    }
    Ok(())
}
