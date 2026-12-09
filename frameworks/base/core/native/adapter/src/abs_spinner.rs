// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsSpinner.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.widget.AbsSpinner. The original AdapterView owns selection and
//! notifications. The concrete Spinner owns popup policy and selected-row layout.

use super::{
    array_adapter::ArrayAdapter,
    view::{AdapterDataSetObserver, AdapterView, AdapterViewOwner, SyncMode, INVALID_POSITION,
        INVALID_ROW_ID},
    Result, SpinnerAdapter,
};
use crate::{
    native_database_observable::DataSetObserver,
    native_view::{resolve_size_and_state, ConstructorResources, LayoutParams, LayoutParamsObject,
        MeasureSpec, View, ViewBinding, ViewContext, ViewGroup, ViewReference},
};
use native_system_resources_client::XmlResourceParser;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard, PoisonError}};

pub(crate) mod saved_state;

pub(super) mod r {
    include!(concat!(env!("OUT_DIR"), "/list_view_ids.rs"));
}

const MATCH_PARENT: i32 = -1;
const WRAP_CONTENT: i32 = -2;
const IMPORTANT_FOR_AUTOFILL_YES: i32 = 1;
const IMPORTANT_FOR_ACCESSIBILITY_YES: i32 = 1;

pub(super) trait AbsSpinnerOwner: AdapterViewOwner<Adapter = dyn SpinnerAdapter> {
    /// Same widget during the original immediate setSelection overload.
    unsafe fn layout_selection(&self, delta: i32, animate: bool) -> Result<()>;
}

#[derive(Default)]
struct Fields {
    /// The original adapter and its registration, retained until replacement or final release.
    adapter: Option<Arc<dyn SpinnerAdapter>>,
    observer: Option<Arc<dyn DataSetObserver>>,
    /// The original position-keyed recycler. Retains each child directly across measuring/layout.
    scrap: BTreeMap<i32, ViewBinding>,
    measure_specs: [i32; 2],
    selection_padding: [i32; 4],
    effective_padding: [i32; 4],
}

pub(super) struct AbsSpinner {
    pub(super) base: AdapterView,
    fields: Mutex<Fields>,
}

impl AbsSpinner {
    pub(super) unsafe fn new(context: Arc<dyn ViewContext>, name: &[u16], ids: &ConstructorResources,
        parser: Option<&mut XmlResourceParser>, source: u32, style: [u32; 2]) -> Result<Self> {
        let base = unsafe { AdapterView::new(context, name, ids, parser, source, style)? };
        Ok(Self { base, fields: Mutex::default() })
    }

    // The derived Spinner has bound the real View before setters can dispatch.
    pub(super) unsafe fn init<O: AbsSpinnerOwner>(&self, owner: &O, context: &Arc<dyn ViewContext>,
        parser: Option<&mut XmlResourceParser>, style: [u32; 2]) -> Result<Option<Arc<dyn SpinnerAdapter>>> {
        let view = self.base.view();
        if view.important_for_autofill() == 0 {
            view.set_important_for_autofill(IMPORTANT_FOR_AUTOFILL_YES);
        }
        unsafe {
            self.base.set_focusable(owner, 1)?;
            view.set_will_not_draw(false)?;
        }
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::ABSSPINNER, style[0], style[1])?,
            None => theme.obtain_styled_attributes_null_classified(&r::ABSSPINNER, style[0], style[1])?,
        };
        view.save_attribute_data_for_styleable()?;
        let adapter = crate::native_system_resources::styled_text_array(&attributes, r::ABSSPINNER_ENTRIES)?
            .map(|entries| {
                let adapter = unsafe { ArrayAdapter::from_texts(context.clone(), r::SIMPLE_SPINNER_ITEM, entries, false)? };
                adapter.set_drop_down_view_resource(r::SIMPLE_SPINNER_DROPDOWN_ITEM);
                Ok::<Arc<dyn SpinnerAdapter>, native_handler_runtime::CallbackFailure>(adapter)
            }).transpose()?;
        attributes.recycle_classified()?;
        Ok(adapter)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn adapter(&self) -> Option<Arc<dyn SpinnerAdapter>> {
        self.fields().adapter.clone()
    }

    pub(super) fn child(&self, index: i32) -> Result<Option<ViewReference>> {
        self.base.group().with_child_at_rooted(index as usize, |_, source| Ok(source.cloned()))
    }

    pub(super) fn selected_view(&self) -> Result<Option<ViewReference>> {
        let (count, position, first) = {
            let state = self.base.state();
            (state.item_count, state.selected_position, state.first_position)
        };
        if count > 0 && position >= 0 { self.child(position.wrapping_sub(first)) } else { Ok(None) }
    }

    pub(super) unsafe fn set_adapter<O: AbsSpinnerOwner>(&self, owner: &Arc<O>,
        next: Option<Arc<dyn SpinnerAdapter>>) -> Result<()> {
        let (previous, observer) = {
            let fields = self.fields();
            (fields.adapter.clone(), fields.observer.clone())
        };
        if let Some(previous) = previous {
            previous.unregister_data_set_observer(observer.as_ref())?;
            unsafe { self.reset_list(owner.as_ref())? };
        }
        let retired = std::mem::replace(&mut self.fields().adapter, next.clone());
        drop(retired);
        self.clear_old_selection();

        if let Some(adapter) = next {
            {
                let mut state = self.base.state();
                state.old_item_count = state.item_count;
            }
            self.base.state().item_count = adapter.count()?;
            unsafe { self.base.check_focus(owner.as_ref())? };
            let observer: Arc<dyn DataSetObserver> = AdapterDataSetObserver::new(owner,
                "android.widget.AdapterView$AdapterDataSetObserver");
            let retired = self.fields().observer.replace(observer.clone());
            drop(retired);
            self.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .register_data_set_observer(Some(&observer))?;
            let position = if self.base.count() > 0 { 0 } else { INVALID_POSITION };
            self.base.set_selected_position_int(owner.as_ref(), position)?;
            self.base.set_next_selected_position_int(owner.as_ref(), position)?;
            if self.base.count() == 0 {
                unsafe { self.base.check_selection_changed(owner)? };
            }
        } else {
            let retired = self.fields().observer.take();
            drop(retired);
            unsafe {
                self.base.check_focus(owner.as_ref())?;
                self.reset_list(owner.as_ref())?;
                self.base.check_selection_changed(owner)?;
            }
        }
        self.base.view().request_layout()
    }

    fn clear_old_selection(&self) {
        let mut state = self.base.state();
        state.old_selected_position = INVALID_POSITION;
        state.old_selected_row_id = INVALID_ROW_ID;
    }

    pub(super) unsafe fn reset_list<O: AbsSpinnerOwner>(&self, owner: &O) -> Result<()> {
        {
            let mut state = self.base.state();
            state.data_changed = false;
            state.need_sync = false;
        }
        let reference = self.base.view().reference()?;
        unsafe { self.base.group().remove_all_views_in_layout(Some(&reference))? };
        self.clear_old_selection();
        self.base.set_selected_position_int(owner, INVALID_POSITION)?;
        self.base.set_next_selected_position_int(owner, INVALID_POSITION)?;
        self.base.view().invalidate()
    }

    pub(super) fn dimensions(&self) -> ([i32; 2], [i32; 4]) {
        let fields = self.fields();
        (fields.measure_specs, fields.effective_padding)
    }

    pub(super) unsafe fn measure<O: AbsSpinnerOwner>(&self, owner: &Arc<O>, specs: [i32; 2]) -> Result<()> {
        let view = self.base.view();
        let own = unsafe { view.resolved_padding()? };
        let padding = {
            let mut fields = self.fields();
            fields.effective_padding = core::array::from_fn(|index| own[index].max(fields.selection_padding[index]));
            fields.effective_padding
        };
        if self.base.state().data_changed {
            unsafe { self.base.handle_data_changed(owner)? };
        }
        let [left, top, right, bottom] = padding;
        let [width, height] = specs;
        let mut preferred_height = top.wrapping_add(bottom);
        let mut preferred_width = 0;
        if MeasureSpec::mode(width) == MeasureSpec::UNSPECIFIED {
            preferred_width = left.wrapping_add(right);
        }
        let position = self.base.selected_item_position();
        if let Some(adapter) = self.adapter().filter(|_| position >= 0) {
            if position < adapter.count()? {
                let child = match self.take_scrap(position)? {
                    Some(recycled) => recycled,
                    None => {
                        let child = adapter.view(position, None, Some(self.base.group()))?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if child.view().important_for_accessibility() == 0 {
                            unsafe { child.view().set_important_for_accessibility(IMPORTANT_FOR_ACCESSIBILITY_YES)? };
                        }
                        child
                    }
                };
                self.put_scrap(position, &child);
                if child.view().layout_params().is_none() {
                    self.with_layout_requests_blocked(|| child.view().set_layout_params(Some(Self::default_params())))?;
                }
                let (child_width, child_height) = child_size(&child)?;
                let [left, top, right, bottom] = view.padding();
                unsafe {
                    child.measure(ViewGroup::child_measure_spec(width, left.wrapping_add(right), child_width),
                        ViewGroup::child_measure_spec(height, top.wrapping_add(bottom), child_height))?;
                }
                preferred_height = preferred_height.wrapping_add(child.view().measured_height());
                preferred_width = child.view().measured_width().wrapping_add(padding[0]).wrapping_add(padding[2]);
            }
        }
        preferred_height = preferred_height.max(unsafe { view.suggested_minimum_height()? });
        preferred_width = preferred_width.max(unsafe { view.suggested_minimum_width()? });
        view.set_measured_dimension(owner.as_ref(), resolve_size_and_state(preferred_width, width, 0),
            resolve_size_and_state(preferred_height, height, 0))?;
        self.fields().measure_specs = specs;
        Ok(())
    }

    pub(super) fn default_params() -> Arc<dyn LayoutParamsObject> {
        Arc::new(LayoutParams::new(MATCH_PARENT, WRAP_CONTENT))
    }

    pub(super) fn with_layout_requests_blocked<T>(&self, operation: impl FnOnce() -> Result<T>) -> Result<T> {
        let previous = std::mem::replace(&mut self.base.state().block_layout_requests, true);
        let result = operation();
        self.base.state().block_layout_requests = previous;
        result
    }

    pub(super) fn set_selection<O: AbsSpinnerOwner>(&self, owner: &O, position: i32) -> Result<()> {
        self.base.set_next_selected_position_int(owner, position)?;
        self.base.view().request_layout()?;
        self.base.view().invalidate()
    }

    pub(super) unsafe fn set_selection_animated<O: AbsSpinnerOwner>(&self, owner: &O, position: i32,
        animate: bool) -> Result<()> {
        let (old, current, first) = {
            let state = self.base.state();
            (state.old_selected_position, state.selected_position, state.first_position)
        };
        let animate = animate && (0..self.base.group().child_count() as i32).contains(&position.wrapping_sub(first));
        if position != old {
            self.with_layout_requests_blocked(|| {
                self.base.set_next_selected_position_int(owner, position)?;
                unsafe { owner.layout_selection(position.wrapping_sub(current), animate) }
            })?;
        }
        Ok(())
    }

    pub(super) unsafe fn point_to_position(&self, x: i32, y: i32) -> Result<i32> {
        for index in (0..self.base.group().child_count() as i32).rev() {
            let child = self.child(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().visibility() == 0 {
                let [left, top, right, bottom] = unsafe { child.view().hit_rect()? };
                if (left..right).contains(&x) && (top..bottom).contains(&y) {
                    return Ok(self.base.first_visible_position().wrapping_add(index));
                }
            }
        }
        Ok(INVALID_POSITION)
    }

    pub(super) fn take_scrap(&self, position: i32) -> Result<Option<ViewReference>> {
        let member = self.fields().scrap.remove(&position);
        member.as_ref().map(ViewBinding::rooted).transpose()
    }

    pub(super) fn put_scrap(&self, position: i32, child: &ViewReference) {
        let replaced = self.fields().scrap.insert(position, child.inward_binding());
        drop(replaced);
    }

    pub(super) fn recycle_children(&self) -> Result<()> {
        let first = self.base.first_visible_position();
        for index in 0..self.base.group().child_count() as i32 {
            let child = self.child(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.put_scrap(first.wrapping_add(index), &child);
        }
        Ok(())
    }

    pub(super) unsafe fn clear_scrap(&self) -> Result<()> {
        let parent = self.base.view().reference()?;
        let count = self.fields().scrap.len();
        for index in 0..count {
            let child = self.fields().scrap.values().nth(index).cloned();
            let child = child.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?.rooted()?;
            unsafe { self.base.group().remove_detached_view(child.allocation()?, true, Some(&parent), Some(&child))? };
        }
        let retired = std::mem::take(&mut self.fields().scrap);
        drop(retired);
        Ok(())
    }

    pub(super) fn restore_selection(&self, selected_id: i64, position: i32) -> Result<()> {
        if selected_id >= 0 {
            {
                let mut state = self.base.state();
                state.data_changed = true;
                state.need_sync = true;
                state.sync_row_id = selected_id;
                state.sync_position = position;
                state.sync_mode = SyncMode::SelectedPosition;
            }
            self.base.view().request_layout()?;
        }
        Ok(())
    }

    pub(super) fn view(&self) -> &Arc<View> { self.base.view() }
}

pub(super) fn child_size(child: &ViewReference) -> Result<(i32, i32)> {
    let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let params = params.group_parameters().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    Ok(params.base().size())
}
