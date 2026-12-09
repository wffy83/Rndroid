// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/Spinner.java
//   Copyright (C) 2007 The Android Open Source Project

//! android.widget.Spinner. One selected adapter child, with the original two popup modes.

mod drop_down_adapter;
mod popup;
pub(super) mod sdk;

use super::{
    abs_spinner::{child_size, r, saved_state, AbsSpinner, AbsSpinnerOwner},
    view::{AdapterView, AdapterViewOwner, ItemSelectedListener, INVALID_POSITION},
    Result, SpinnerAdapter,
};
use crate::{
    native_abs_saved_state::{SavedState, SavedStateLease},
    native_accessibility_manager::event::AccessibilityEvent,
    native_accessibility_node_info::AccessibilityNode,
    native_autofill_manager::value::AutofillValue,
    native_motion_event::MotionEvent,
    native_view::{
        object_owner::check_ui_owner, ConstructorResources, HierarchyState, LayoutParams,
        LayoutParamsObject, MeasureSpec, View, ViewContext, ViewGroup, ViewGroupLayout,
        ViewObject, ViewReadLoan, ViewReference,
    },
};
use native_system_resources_client::{Theme, XmlResourceParser};
use popup::SpinnerPopup;
use std::{
    ffi::c_void,
    sync::{atomic::{AtomicI32, Ordering::Relaxed}, Arc, OnceLock, Weak},
};

const CLASS: &[u16] = crate::native_view::declaration_name!("android.widget.Spinner");
const HORIZONTAL_MASK: i32 = 7;
const CENTER_HORIZONTAL: i32 = 1;
const RIGHT: i32 = 5;
const CENTER: i32 = 17;
const START: i32 = 0x0080_0003;
pub(crate) const MODE_THEME: i32 = -1;
pub(crate) use r::{ACTION_DROP_DOWN_STYLE, SPINNER_STYLE};
const SAMPLE_ITEMS: i32 = 15;

pub(crate) struct Spinner {
    base: AbsSpinner,
    same: Weak<Self>,
    popup: OnceLock<SpinnerPopup>,
    gravity: AtomicI32,
    flags: OnceLock<bool>,
}

impl Spinner {
    /// Original most-specific XML and APP constructor. All views, attributes
    /// and adapters belong to the synchronous constructor's original Looper.
    pub(crate) unsafe fn new(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        mut parser: Option<&mut XmlResourceParser>, source: u32, style: [u32; 2],
        mode: i32, popup_theme: Option<Theme>) -> Result<Arc<Self>> {
        let base = unsafe { AbsSpinner::new(context.clone(), CLASS, ids, parser.as_deref_mut(), source, style)? };
        let spinner = Arc::new_cyclic(|same| Self {
            base, same: same.clone(), popup: OnceLock::new(),
            gravity: AtomicI32::new(CENTER), flags: OnceLock::new(),
        });
        let allocation: Arc<dyn ViewObject> = spinner.clone();
        spinner.view().bind_allocation(&allocation);
        let adapter = unsafe { spinner.base.init(spinner.as_ref(), &context, parser.as_deref_mut(), style)? };
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser.as_deref_mut() {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::SPINNER, style[0], style[1])?,
            None => theme.obtain_styled_attributes_null_classified(&r::SPINNER, style[0], style[1])?,
        };
        spinner.view().save_attribute_data_for_styleable()?;
        let mode = if mode == MODE_THEME { attributes.get_int(r::SPINNER_SPINNERMODE, 0)? } else { mode };
        let popup = unsafe { SpinnerPopup::new(&spinner, context, parser, style, mode, popup_theme, &attributes)? };
        let _ = spinner.popup.set(popup);
        spinner.gravity.store(attributes.get_int(r::SPINNER_GRAVITY, CENTER)?, Relaxed);
        let disable_children = attributes.get_boolean_classified(r::SPINNER_DISABLECHILDRENWHENDISABLED, false)?;
        let _ = spinner.flags.set(disable_children);
        attributes.recycle_classified()?;
        if adapter.is_some() { spinner.set_adapter(adapter)?; }
        Ok(spinner)
    }

    pub(crate) fn view(&self) -> &Arc<View> { self.base.view() }

    pub(crate) fn own_reference(&self) -> Result<Arc<Self>> {
        self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn selection(&self) -> i32 { self.base.base.selected_item_position() }

    pub(crate) fn count(&self) -> i32 { self.base.base.count() }

    pub(super) fn item_click_listener_failure() -> native_handler_runtime::CallbackFailure {
        native_throwable_sdk::runtime_exception_message(Some(
            crate::native_view::declaration_name!("setOnItemClickListener cannot be used with a spinner.")))
    }

    pub(crate) fn set_selection(&self, position: i32) -> Result<()> {
        check_ui_owner(self.view())?;
        self.base.set_selection(self, position)
    }

    pub(crate) fn set_selected_listener(&self, listener: Option<Arc<dyn ItemSelectedListener>>) {
        self.base.base.set_on_item_selected_listener(listener);
    }

    pub(crate) fn set_selection_animated(&self, position: i32, animate: bool) -> Result<()> {
        check_ui_owner(self.view())?;
        unsafe { self.base.set_selection_animated(self, position, animate) }
    }

    pub(crate) fn set_adapter(&self, adapter: Option<Arc<dyn SpinnerAdapter>>) -> Result<()> {
        check_ui_owner(self.view())?;
        if matches!(self.popup()?.mode, popup::Mode::Absent) { return Ok(()); }
        let owner = self.own_reference()?;
        unsafe {
            self.base.set_adapter(&owner, adapter.clone())?;
            self.base.clear_scrap()?;
        }
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if context.application_target_sdk()? >= 21 {
            if let Some(adapter) = &adapter {
                if adapter.view_type_count()? != 1 {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(
                        crate::native_view::declaration_name!("Spinner adapter view type count must be 1"))));
                }
            }
        }
        unsafe { self.popup()?.set_adapter(adapter) }
    }

    fn popup(&self) -> Result<&SpinnerPopup> {
        self.popup.get().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn gravity(&self) -> i32 { self.gravity.load(Relaxed) }

    pub(crate) fn set_gravity(&self, gravity: i32) -> Result<()> {
        check_ui_owner(self.view())?;
        if gravity != self.gravity() {
            let gravity = if gravity & HORIZONTAL_MASK == 0 { gravity | START } else { gravity };
            self.gravity.store(gravity, Relaxed);
            self.view().request_layout()?;
        }
        Ok(())
    }

    unsafe fn make_view(&self, position: i32, add: bool) -> Result<ViewReference> {
        let reusable = if !self.base.base.state().data_changed { self.base.take_scrap(position)? } else { None };
        let child = match reusable {
            Some(child) => child,
            None => self.base.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .view(position, None, Some(self.base.base.group()))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        };
        let group = self.base.base.group();
        let parent = self.view().reference()?;
        let params = child.view().layout_params().and_then(|params| params.group_parameters().cloned())
            .unwrap_or_else(AbsSpinner::default_params);
        unsafe { group.add_view_in_layout(&child, 0, params, Some(&parent))? };
        let allocation = child.allocation()?;
        unsafe { allocation.set_selected(self.has_focus())? };
        if self.flags.get().copied().unwrap_or(false) {
            child.with_read(|read| unsafe { allocation.set_enabled_in_read(self.view().is_enabled(), read) })?;
        }
        let ([width, height], [left, top, right, bottom]) = self.base.dimensions();
        let (child_width, child_height) = child_size(&child)?;
        unsafe {
            child.measure(ViewGroup::child_measure_spec(width, left.wrapping_add(right), child_width),
                ViewGroup::child_measure_spec(height, top.wrapping_add(bottom), child_height))?;
        }
        let height = child.view().measured_height();
        let child_top = top.wrapping_add(self.view().measured_height().wrapping_sub(bottom)
            .wrapping_sub(top).wrapping_sub(height) / 2);
        unsafe { child.layout(0, child_top, child.view().measured_width(), child_top.wrapping_add(height))? };
        if !add {
            unsafe { group.remove_view_in_layout(Some(allocation), Some(&parent), Some(&child))? };
        }
        Ok(child)
    }

    unsafe fn content_width<A: super::Adapter + ?Sized>(&self, adapter: &A) -> Result<i32> {
        let [width, height] = [self.view().measured_width(), self.view().measured_height()]
            .map(|size| MeasureSpec::make(size, MeasureSpec::UNSPECIFIED));
        let count = adapter.count()?;
        let selected = self.selection().max(0);
        let end = count.min(selected.wrapping_add(SAMPLE_ITEMS));
        let start = 0.max(selected.wrapping_sub(SAMPLE_ITEMS.wrapping_sub(end.wrapping_sub(selected))));
        let mut row = None;
        let mut view_type = 0;
        let mut content_width = 0;
        for position in start..end {
            let next = adapter.item_view_type(position)?;
            if next != view_type {
                row = None;
                view_type = next;
            }
            let child = adapter.view(position, row.as_ref(), Some(self.base.base.group()))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().layout_params().is_none() {
                child.view().set_layout_params(Some(Arc::new(LayoutParams::new(-2, -2))))?;
            }
            unsafe { child.measure(width, height)? };
            content_width = content_width.max(child.view().measured_width());
            row = Some(child);
        }
        Ok(content_width)
    }
}

impl AdapterViewOwner for Spinner {
    type Adapter = dyn SpinnerAdapter;

    fn adapter_view(&self) -> &AdapterView { &self.base.base }

    fn adapter(&self) -> Result<Option<Arc<dyn SpinnerAdapter>>> { Ok(self.base.adapter()) }

    fn set_adapter(&self, adapter: Option<Arc<dyn SpinnerAdapter>>) -> Result<()> {
        self.set_adapter(adapter)
    }

    fn selected_view(&self) -> Result<Option<ViewReference>> { self.base.selected_view() }

    fn set_selection(&self, position: i32) -> Result<()> { self.set_selection(position) }
}

impl AbsSpinnerOwner for Spinner {
    unsafe fn layout_selection(&self, _delta: i32, _animate: bool) -> Result<()> {
        let owner = self.own_reference()?;
        if self.base.base.state().data_changed {
            unsafe { self.base.base.handle_data_changed(&owner)? };
        }
        if self.count() == 0 { return unsafe { self.base.reset_list(self) }; }
        let next = self.base.base.state().next_selected_position;
        if next >= 0 { self.base.base.set_selected_position_int(self, next)?; }
        self.base.recycle_children()?;
        let parent = self.view().reference()?;
        unsafe { self.base.base.group().remove_all_views_in_layout(Some(&parent))? };
        let selected = self.base.base.state().selected_position;
        self.base.base.state().first_position = selected;
        if self.base.adapter().is_some() {
            let child = unsafe { self.make_view(selected, true)? };
            let (_, [left, _, right, _]) = self.base.dimensions();
            let available = self.view().width().wrapping_sub(left).wrapping_sub(right);
            let width = child.view().measured_width();
            let gravity = self.gravity();
            let absolute = if gravity & 0x0080_0000 != 0 && self.view().layout_direction()? == 1 {
                match gravity & 7 { 3 => RIGHT, RIGHT => 3, other => other }
            } else { gravity & HORIZONTAL_MASK };
            let offset = match absolute {
                CENTER_HORIZONTAL => left.wrapping_add(available / 2).wrapping_sub(width / 2),
                RIGHT => left.wrapping_add(available).wrapping_sub(width),
                _ => left,
            };
            unsafe { child.view().offset_left_and_right(offset)? };
        }
        unsafe { self.base.clear_scrap()? };
        self.view().invalidate()?;
        unsafe { self.base.base.check_selection_changed(&owner)? };
        let selected = {
            let mut state = self.base.base.state();
            state.data_changed = false;
            state.need_sync = false;
            state.selected_position
        };
        self.base.base.set_next_selected_position_int(self, selected)
    }
}

#[allow(private_interfaces, reason = "Accessibility events and nodes stay in Framework")]
impl ViewObject for Spinner {
    fn declaration_name(&self) -> Result<&'static [u16]> { Ok(CLASS) }
    fn accessibility_class_name(&self) -> &'static [u16] { CLASS }
    unsafe fn initialize_accessibility_node(&self, node: &mut AccessibilityNode) -> Result<()> {
        unsafe { self.base.base.initialize_accessibility_node(self, node)?; }
        if self.base.adapter().is_some() {
            node.set_property(AccessibilityNode::OPENS_POPUP, true);
        }
        Ok(())
    }
    unsafe fn initialize_accessibility_event(&self, event: &mut AccessibilityEvent) -> Result<()> {
        unsafe { self.base.base.initialize_accessibility_event(self, event) }
    }
    unsafe fn dispatch_populate_accessibility_event(&self, event: &mut AccessibilityEvent) -> Result<bool> {
        unsafe { self.base.base.dispatch_populate_accessibility_event(self, event) }
    }
    unsafe fn augment_accessibility_event(
        &self, child: &ViewReference, event: &mut AccessibilityEvent,
    ) -> Result<bool> {
        unsafe { self.base.base.augment_accessibility_event(self, child, event) }
    }
    fn inherited_view(&self) -> Arc<View> { self.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.base.base.group().clone()) }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { Some(self) }
    fn spinner_superclass(&self) -> Option<&Spinner> { Some(self) }
    fn on_finish_inflate(&self) -> Result<()> { Ok(()) }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool> { Ok(false) }
    fn resolve_layout_params(&self) -> Result<()> { self.base.base.group().resolve_layout_params_super() }
    fn has_transient_state(&self) -> bool { self.base.base.group().has_transient_state() }
    fn request_layout_override(&self, view: &View) -> Result<()> {
        if self.base.base.state().block_layout_requests { return Ok(()); }
        view.request_layout_super()
    }

    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<()> {
        unsafe { self.view().invalidate_drawable_super(who) }
    }

    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<()> {
        unsafe { self.base.measure(&self.own_reference()?, [width, height])? };
        if MeasureSpec::mode(width) == MeasureSpec::AT_MOST {
            if let Some(adapter) = self.base.adapter() {
                let content = unsafe { self.content_width(adapter.as_ref())? };
                let content = unsafe { self.popup()?.add_view_background_padding(self.view(), content)? };
                let measured = self.view().measured_width();
                self.view().set_measured_dimension(self, measured.max(content).min(MeasureSpec::size(width)),
                    self.view().measured_height())?;
            }
        }
        Ok(())
    }

    unsafe fn on_layout(&self, _changed: bool, _left: i32, _top: i32, _right: i32, _bottom: i32) -> Result<()> {
        self.base.base.on_layout();
        let previous = std::mem::replace(&mut self.base.base.state().in_layout, true);
        let result = unsafe { self.layout_selection(0, false) };
        self.base.base.state().in_layout = previous;
        result
    }

    fn get_baseline_in_read(&self, _read: &ViewReadLoan<'_>) -> Result<i32> {
        let mut child = self.base.child(0)?;
        if child.is_none() {
            if let Some(adapter) = self.base.adapter() {
                if adapter.count()? > 0 {
                    let first = unsafe { self.make_view(0, false)? };
                    self.base.put_scrap(0, &first);
                    child = Some(first);
                }
            }
        }
        let Some(child) = child else { return Ok(-1); };
        let baseline = child.get_baseline()?;
        Ok(if baseline >= 0 { child.view().bounds()[1].wrapping_add(baseline) } else { -1 })
    }

    unsafe fn perform_click(&self) -> Result<bool> {
        if !unsafe { self.view().perform_click_super(self)? } {
            let popup = self.popup()?;
            if !popup.is_showing() { unsafe { popup.show(self)? }; }
        }
        Ok(true)
    }

    unsafe fn resolve_pointer_icon_type(&self, source: &ViewReference, event: &MotionEvent) -> Result<Option<i32>> {
        let view = self.view();
        if view.assigned_pointer_icon_type().is_none() && view.is_clickable() && view.is_enabled() {
            return Ok(Some(1002)); // PointerIcon.TYPE_HAND
        }
        unsafe { view.resolve_pointer_icon_type_super(self, source, event) }
    }

    unsafe fn on_touch_event_super(&self, event: &MotionEvent) -> Result<bool> {
        if unsafe { self.popup()?.on_touch(event)? } { return Ok(true); }
        unsafe { self.view().on_touch_event_super(self, event) }
    }

    unsafe fn set_enabled_in_read(&self, enabled: bool, read: &ViewReadLoan<'_>) -> Result<()> {
        unsafe { self.view().set_enabled_super(enabled, read)? };
        if self.flags.get().copied().unwrap_or(false) {
            let group = self.base.base.group();
            for index in 0..group.child_count() as i32 {
                let child = self.base.child(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let allocation = child.allocation()?;
                child.with_read(|read| unsafe { allocation.set_enabled_in_read(enabled, read) })?;
            }
        }
        Ok(())
    }

    unsafe fn on_detached_from_window(&self) -> Result<()> {
        self.base.base.on_detached_from_window()?;
        if let Some(popup) = self.popup.get() { unsafe { popup.detach(self)? }; }
        Ok(())
    }

    unsafe fn on_save_instance_state(&self) -> Result<Option<SavedStateLease>> {
        let parent = self.view().on_save_instance_state_super()?;
        let selected = self.base.base.selected_item_id();
        let position = if selected >= 0 { self.selection() } else { INVALID_POSITION };
        let abs = saved_state::new(parent.as_ref(), selected, position, None)?;
        saved_state::new(Some(&abs), 0, 0, Some(self.popup()?.is_showing())).map(Some)
    }

    unsafe fn on_restore_instance_state(&self, state: Option<&SavedStateLease>) -> Result<()> {
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (_, _, show) = state.spinner_saved_state().filter(|(_, _, popup)| popup.is_some())
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let abs = state.abs_saved_state().and_then(|state| state.super_state())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let (id, position, _) = abs.spinner_saved_state().filter(|(_, _, popup)| popup.is_none())
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let parent = abs.abs_saved_state().and_then(|state| state.super_state()).map(SavedState::rooted).transpose()?;
        unsafe { self.view().on_restore_instance_state_super(self, parent.as_ref())? };
        self.base.restore_selection(id, position)?;
        if show == Some(true) { unsafe { self.popup()?.restore_after_layout(self)? }; }
        Ok(())
    }

    unsafe fn dispatch_restore_instance_state(&self, state: Option<&HierarchyState>) -> Result<()> {
        unsafe {
            self.view().dispatch_restore_instance_state_super(self, state)?;
            self.base.base.handle_data_changed(&self.own_reference()?)
        }
    }

    fn get_autofill_type(&self) -> Result<i32> {
        Ok(if self.view().is_enabled() { crate::native_autofill_manager::value::LIST } else { 0 })
    }
}

impl Spinner {
    fn autofill_value(&self) -> Option<AutofillValue> {
        self.view().is_enabled().then(|| AutofillValue::List(self.selection()))
    }

    fn autofill(&self, value: Option<&AutofillValue>) -> Result<()> {
        if !self.view().is_enabled() { return Ok(()); }
        let value = value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let AutofillValue::List(position) = value {
            return self.set_selection(*position);
        }
        let mut message: Vec<u16> = value.java_string()?.encode_utf16().collect();
        message.extend(" could not be autofilled into ".encode_utf16());
        message.extend(unsafe { self.to_string_utf16()? });
        crate::log_println::println(5, crate::native_view::declaration_name!("AbsSpinner"), &message);
        Ok(())
    }
}

impl ViewGroupLayout for Spinner {
    fn check_add_view(&self, _group: &ViewGroup) -> Result<()> {
        Err(native_throwable_sdk::unsupported_operation_message(Some(
            crate::native_view::declaration_name!("addView(View, int, LayoutParams) is not supported in AdapterView"))))
    }

    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>> {
        Ok(Some(AbsSpinner::default_params()))
    }

    fn on_view_removed(&self, _child: &Arc<dyn ViewObject>, _parent: Option<&ViewReference>,
        _source: Option<&ViewReference>) -> Result<()> { Ok(()) }

    unsafe fn generate_layout_params(&self, parser: &mut XmlResourceParser) -> Result<Arc<dyn LayoutParamsObject>> {
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(unsafe { LayoutParams::new_xml(context.as_ref(), parser)? })
    }

    fn check_layout_params(&self, _params: &Arc<dyn LayoutParamsObject>) -> Result<bool> { Ok(true) }

    fn copy_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(LayoutParams::copy_of(params.base())))
    }
}
