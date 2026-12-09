// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/Spinner.java
//   Copyright (C) 2007 The Android Open Source Project

//! Spinner's dialog and dropdown presentations use the original AlertDialog
//! and ListPopupWindow; the selected row and adapter remain in AbsSpinner.

use super::{drop_down_adapter::DropDownAdapter, r, Result, Spinner, SpinnerAdapter};
use crate::{
    native_adapter::{list_view::ListView, ItemClickListener},
    native_alert_controller::resources as alert_ids,
    native_alert_dialog::AlertDialog,
    native_context_theme_wrapper_window::WindowThemeContext,
    native_dialog::{Dialog, DialogReference},
    native_graphics_drawable::Insets,
    native_motion_event::MotionEvent,
    native_popup_window::{list_popup::ListPopupWindow, ActionItemPopup, ForwardingListener},
    native_spannable::TextRef,
    native_view::{DrawableReference, View, ViewContext, ViewObject, ViewReference},
    native_view_tree_observer::{OnGlobalLayoutListener, ViewTreeObserverLease},
    native_window::DefaultFeatureResources,
    native_window_manager_impl::WindowManagerImpl,
};
use native_system_resources_client::{Theme, ThemedTypedArray, XmlResourceParser};
use std::{rc::Rc, sync::{Arc, Mutex, MutexGuard, PoisonError, Weak}};

pub(super) enum Mode {
    Dialog(Mutex<Option<DialogReference>>),
    Dropdown(Arc<ListPopupWindow>),
    Absent,
}

pub(super) struct SpinnerPopup {
    pub(super) context: Arc<dyn ViewContext>,
    pub(super) mode: Mode,
    fields: Mutex<Fields>,
    forwarding: Option<Arc<ForwardingListener>>,
}

struct Fields {
    adapter: Option<Arc<DropDownAdapter>>,
    prompt: Option<TextRef>,
    width: i32,
    /// Observer owns the callback, and the callback owns only a weak Spinner link.
    updating: Option<Arc<LayoutListener>>,
    restoring: Option<Arc<LayoutListener>>,
}

impl Fields {
    fn listener(&mut self, restore: bool) -> &mut Option<Arc<LayoutListener>> {
        if restore { &mut self.restoring } else { &mut self.updating }
    }
}

impl SpinnerPopup {
    pub(super) unsafe fn new(spinner: &Arc<Spinner>, base: Arc<dyn ViewContext>,
        parser: Option<&mut XmlResourceParser>, style: [u32; 2], mode: i32,
        popup_theme: Option<Theme>, attrs: &ThemedTypedArray) -> Result<Self> {
        let popup_style = if popup_theme.is_some() { 0 } else {
            attrs.get_resource_id_classified(r::SPINNER_POPUPTHEME, 0)? as u32
        };
        let context: Arc<dyn ViewContext> = if popup_theme.is_some() || popup_style != 0 {
            if let Some(window) = base.dialog_window_context()? {
                let wrapped = unsafe { WindowThemeContext::new(window, popup_style)? };
                if let Some(theme) = popup_theme { wrapped.set_resolved_theme(theme); }
                wrapped
            } else {
                use crate::native_context_theme_wrapper::InflationThemeContext;
                match popup_theme {
                    Some(theme) => unsafe { InflationThemeContext::new_with_theme(base, theme)? },
                    None => unsafe { InflationThemeContext::new(base, popup_style)? },
                }
            }
        } else { base };

        let prompt = attrs.get_string_units_classified(r::SPINNER_PROMPT)?
            .map(crate::native_spannable::PlainText::from_owned);
        let mut width = 0;
        let mode = match mode {
            0 => Mode::Dialog(Mutex::new(None)),
            1 => {
                let mut parser = parser;
                let dropdown = unsafe { ListPopupWindow::for_spinner(context.clone(), parser.as_deref_mut(), style)? };
                let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut attributes = if let Some(parser) = parser {
                    theme.obtain_styled_attributes_xml_classified(parser, &r::SPINNER, style[0], style[1])?
                } else {
                    theme.obtain_styled_attributes_null_classified(&r::SPINNER, style[0], style[1])?
                };
                width = match attributes.get_type(r::SPINNER_DROPDOWNWIDTH)? {
                    5 => attributes.get_dimension_pixel_size(r::SPINNER_DROPDOWNWIDTH, -2)?,
                    16..=31 => attributes.get_integer(r::SPINNER_DROPDOWNWIDTH, -2)?,
                    _ => -2,
                };
                let drawable = |index| crate::native_system_resources::styled_drawable(&attributes, index)
                    .map(|value| value.map(|value| Arc::new(Mutex::new(value))));
                let selector = drawable(r::SPINNER_DROPDOWNSELECTOR)?;
                let background = drawable(r::SPINNER_POPUPBACKGROUND)?;
                attributes.recycle_classified()?;
                dropdown.set_anchor(Some(&spinner.view().reference()?));
                let target = Arc::downgrade(spinner);
                let click: Arc<dyn ItemClickListener> = Arc::new(move |_: &ViewReference,
                    view: Option<&ViewReference>, position, _| {
                    let Some(spinner) = target.upgrade() else { return Ok(()); };
                    unsafe { spinner.popup()?.select(&spinner, view, position) }
                });
                unsafe { dropdown.configure_spinner(selector, background, click)? };
                Mode::Dropdown(dropdown)
            }
            _ => Mode::Absent,
        };
        let forwarding = if matches!(&mode, Mode::Dropdown(_)) {
            let source = spinner.view().reference()?;
            let target: Arc<dyn ActionItemPopup> = spinner.clone();
            Some(unsafe { ForwardingListener::new_action_item(Arc::downgrade(&target), &source)? })
        } else { None };
        Ok(Self { context, mode, forwarding,
            fields: Mutex::new(Fields { adapter: None, prompt, width, updating: None, restoring: None }),
        })
    }

    pub(super) fn prompt(&self) -> Option<TextRef> { lock(&self.fields).prompt.clone() }

    pub(super) fn set_prompt(&self, value: Option<TextRef>) {
        let retired = std::mem::replace(&mut lock(&self.fields).prompt, value);
        drop(retired);
    }

    pub(super) fn width(&self) -> i32 { lock(&self.fields).width }

    pub(super) fn set_width(&self, width: i32) { lock(&self.fields).width = width; }

    pub(super) fn require_mode(&self) -> Result<()> {
        if matches!(self.mode, Mode::Absent) {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        Ok(())
    }

    fn adapter(&self) -> Option<Arc<DropDownAdapter>> { lock(&self.fields).adapter.clone() }

    pub(super) unsafe fn set_adapter(&self, adapter: Option<Arc<dyn SpinnerAdapter>>) -> Result<()> {
        let theme = unsafe { self.context.view_theme()? };
        let adapter = unsafe { DropDownAdapter::new(adapter, theme)? };
        if let Mode::Dropdown(popup) = &self.mode { popup.set_adapter(Some(adapter.clone()))?; }
        let previous = lock(&self.fields).adapter.replace(adapter);
        drop(previous);
        Ok(())
    }

    pub(super) fn is_showing(&self) -> bool {
        match &self.mode {
            Mode::Dropdown(popup) => popup.is_showing(),
            Mode::Dialog(popup) => {
                let dialog = lock(popup).clone();
                dialog.is_some_and(|dialog| unsafe { dialog.borrow_on_owner() }.is_showing())
            }
            Mode::Absent => false,
        }
    }

    pub(super) unsafe fn dismiss(&self) -> Result<()> {
        match &self.mode {
            Mode::Dropdown(popup) => unsafe { popup.dismiss() },
            Mode::Dialog(active) => {
                let dialog = lock(active).take();
                if let Some(dialog) = dialog { dialog.dismiss()?; }
                Ok(())
            }
            Mode::Absent => Ok(()),
        }
    }

    pub(super) unsafe fn detach(&self, spinner: &Spinner) -> Result<()> {
        let restoring = unsafe { self.remove_layout_listener(spinner, true, None) };
        restoring.and(unsafe { self.dismiss() })
    }

    pub(super) unsafe fn on_touch(&self, event: &MotionEvent) -> Result<bool> {
        self.forwarding.as_ref().map_or(Ok(false), |forwarder| unsafe { forwarder.on_touch(event) })
    }

    pub(super) unsafe fn show(&self, spinner: &Spinner) -> Result<()> {
        match &self.mode {
            Mode::Dialog(active) => unsafe { self.show_dialog(spinner, active) },
            Mode::Absent => Err(native_throwable_sdk::null_pointer_failure()),
            Mode::Dropdown(popup) => {
                let already_showing = popup.is_showing();
                unsafe { self.show_dropdown(spinner, popup)? };
                let list = popup.list().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe {
                    list.set_choice_mode(1)?;
                    apply_list_text_direction(spinner.view(), list.inherited_view().as_ref())?;
                }
                popup.set_selection(spinner.selection())?;
                if !already_showing {
                    let listener = unsafe { self.add_layout_listener(spinner, false)? };
                    popup.set_on_dismiss(Arc::new(move || {
                        let Some(spinner) = listener.spinner.upgrade() else { return Ok(()); };
                        unsafe { spinner.popup()?.remove_layout_listener(&spinner, false, Some(&listener)) }
                    }));
                }
                Ok(())
            }
        }
    }

    unsafe fn show_dialog(&self, spinner: &Spinner, active: &Mutex<Option<DialogReference>>) -> Result<()> {
        let adapter = self.adapter();
        let Some(adapter) = adapter else { return Ok(()); };
        let context = self.context.dialog_window_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resolved = crate::native_framework_resources::AssetManagerValue::default();
        unsafe { crate::native_system_resources::resolve_theme_attribute(&theme, alert_ids::ALERT_DIALOG_THEME, &resolved, true)? };
        let style = unsafe { resolved.with_fields(|value| value.resource_id as u32) };
        let ids = DefaultFeatureResources { options_panel: alert_ids::DEFAULT_WINDOW_FEATURE_OPTIONS_PANEL,
            context_menu: alert_ids::DEFAULT_WINDOW_FEATURE_CONTEXT_MENU };
        let manager = self.context.window_manager_reference()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager_root = unsafe { WindowManagerImpl::from_sdk_reference(&manager)? };
        let alert = Rc::new(unsafe { AlertDialog::new_before_bind(context, style, &ids, || Ok(Some(manager_root.clone())))? });
        let dialog = unsafe { Dialog::bind(alert.clone(), || Ok(manager_root.clone()))? };
        unsafe { alert.finish_constructor(&dialog)? };
        let controller = alert.controller()?;
        let title = self.prompt();
        if let Some(title) = title {
            let units = title.rooted().text().string_value()?;
            unsafe { controller.set_title(Some(title), Some(units.as_slice()))? };
        }
        let target = spinner.same.clone();
        let click: Arc<dyn ItemClickListener> = Arc::new(move |_: &ViewReference,
            _: Option<&ViewReference>, position, _| {
            let Some(spinner) = target.upgrade() else { return Ok(()); };
            unsafe { spinner.popup()?.select(&spinner, None, position) }
        });
        unsafe { controller.prepare_list(adapter, click, Some(spinner.selection()))? };
        alert.dialog().set_canceled_on_touch_outside(true);
        let list = controller.list_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { apply_list_text_direction(spinner.view(), list.view())? };
        let binding = dialog.inward_binding();
        let self_dialog = binding.clone();
        let target = spinner.same.clone();
        alert.dialog().set_dismiss_listener(Arc::new(move || {
            if let Some(spinner) = target.upgrade() {
                if let Mode::Dialog(active) = &spinner.popup()?.mode {
                    retire_dialog(active, &binding);
                }
            }
            Ok(())
        }));
        let retired = lock(active).replace(dialog);
        drop(retired);
        if let Err(error) = unsafe { alert.dialog().show() } {
            retire_dialog(active, &self_dialog);
            return Err(error);
        }
        Ok(())
    }

    unsafe fn select(&self, spinner: &Spinner, row: Option<&crate::native_view::ViewReference>,
        position: i32) -> Result<()> {
        spinner.set_selection(position)?;
        if spinner.base.base.on_item_click_listener().is_some() {
            use super::super::Adapter;
            let adapter = self.adapter().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { spinner.base.base.perform_item_click(row, position, adapter.item_id(position)?)? };
        }
        unsafe { self.dismiss() }
    }

    unsafe fn show_dropdown(&self, spinner: &Spinner, popup: &ListPopupWindow) -> Result<()> {
        let background = popup.background();
        let padding = unsafe { drawable_padding(background.as_ref())? };
        let [left, _, right, _] = spinner.view().padding();
        let width = spinner.view().width();
        let inner_width = width.wrapping_sub(left).wrapping_sub(right);
        let configured = self.width();
        let content = match configured {
            -2 => {
                let adapter = self.adapter();
                let measured = adapter.as_ref().map_or(Ok(0), |adapter| unsafe { spinner.content_width(adapter.as_ref()) })?;
                let resources = unsafe { self.context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
                    .map_err(|failure| failure.into_callback_failure())?;
                let limit = metrics.fields().width_pixels.wrapping_sub(padding.left).wrapping_sub(padding.right);
                measured.wrapping_add(padding.left).wrapping_add(padding.right).min(limit).max(inner_width)
            }
            -1 => inner_width,
            _ => configured,
        };
        unsafe { popup.set_content_width(content)? };
        let offset = if spinner.view().layout_direction()? == 1 {
            padding.right.wrapping_add(width.wrapping_sub(right).wrapping_sub(popup.width()))
        } else { left.wrapping_sub(padding.left) };
        popup.set_offset(0, offset);
        popup.disable_input_method();
        unsafe { popup.show() }
    }

    pub(super) unsafe fn add_view_background_padding(&self, view: &View, value: i32) -> Result<i32> {
        let background = view.background();
        let padding = unsafe { drawable_padding(background.as_ref())? };
        Ok(value.wrapping_add(padding.left).wrapping_add(padding.right))
    }

    pub(super) unsafe fn restore_after_layout(&self, spinner: &Spinner) -> Result<()> {
        unsafe { self.add_layout_listener(spinner, true) }.map(|_| ())
    }

    unsafe fn add_layout_listener(&self, spinner: &Spinner, restore: bool) -> Result<Arc<LayoutListener>> {
        if let Some(listener) = lock(&self.fields).listener(restore).clone() { return Ok(listener); }
        let listener = Arc::new(LayoutListener { spinner: spinner.same.clone(), restore });
        unsafe { observer(spinner)? }.add_global_layout_callback(listener.clone())?;
        *lock(&self.fields).listener(restore) = Some(listener.clone());
        Ok(listener)
    }

    unsafe fn remove_layout_listener(&self, spinner: &Spinner, restore: bool,
        expected: Option<&LayoutListener>) -> Result<()> {
        let listener = {
            let mut fields = lock(&self.fields);
            let slot = fields.listener(restore);
            if let Some(expected) = expected {
                if slot.as_ref().is_none_or(|listener| !std::ptr::eq(listener.as_ref(), expected)) {
                    return Ok(());
                }
            }
            slot.take()
        };
        if let Some(listener) = listener {
            let listener: Arc<dyn OnGlobalLayoutListener> = listener;
            unsafe { observer(spinner)? }.remove_global_layout_callback(&listener)?;
        }
        Ok(())
    }
}

impl ActionItemPopup for Spinner {
    unsafe fn start(&self) -> Result<bool> {
        let popup = self.popup()?;
        if !popup.is_showing() { unsafe { popup.show(self)? }; }
        Ok(true)
    }

    unsafe fn stop(&self) -> Result<bool> {
        unsafe { self.popup()?.dismiss()? };
        Ok(true)
    }

    fn list(&self) -> Option<Arc<ListView>> {
        match &self.popup.get()?.mode { Mode::Dropdown(popup) => popup.list(), _ => None }
    }
}

struct LayoutListener { spinner: Weak<Spinner>, restore: bool }

impl OnGlobalLayoutListener for LayoutListener {
    fn capture_callback(&self) -> Result<Option<native_application_abi::fields::CallbackSource>> {
        let Some(spinner) = self.spinner.upgrade() else { return Ok(None); };
        Ok(Some(spinner.view().reference()?.callback_source()))
    }

    unsafe fn on_global_layout(&self) -> Result<()> {
        let Some(spinner) = self.spinner.upgrade() else { return Ok(()); };
        let popup = spinner.popup()?;
        let active = lock(&popup.fields).listener(self.restore).as_ref()
            .is_some_and(|listener| std::ptr::eq(listener.as_ref(), self));
        if !active { return Ok(()); }
        if self.restore {
            if !popup.is_showing() { unsafe { popup.show(&spinner)? }; }
            return unsafe { popup.remove_layout_listener(&spinner, true, Some(self)) };
        }
        if let Mode::Dropdown(window) = &popup.mode {
            if !unsafe { spinner.view().is_visible_to_user(spinner.as_ref())? } {
                return unsafe { popup.dismiss() };
            }
            unsafe { popup.show_dropdown(&spinner, window)? };
        }
        Ok(())
    }
}

unsafe fn observer(spinner: &Spinner) -> Result<ViewTreeObserverLease> {
    let source = spinner.view().reference()?;
    unsafe { spinner.view().get_view_tree_observer_super(&source) }
}

unsafe fn apply_list_text_direction(anchor: &View, child: &View) -> Result<()> {
    unsafe {
        child.set_text_direction(anchor.text_direction())?;
        child.set_text_alignment(anchor.text_alignment())
    }
}

unsafe fn drawable_padding(background: Option<&DrawableReference>) -> Result<Insets> {
    let mut padding = Insets::default();
    if let Some(background) = background {
        unsafe { crate::native_view::with_drawable(background, |value| value.get_padding(&mut padding))? };
    }
    Ok(padding)
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn retire_dialog(active: &Mutex<Option<DialogReference>>, target: &crate::native_dialog::DialogBinding) {
    let retired = {
        let mut active = lock(active);
        if active.as_ref().is_some_and(|dialog| target.names(dialog)) { active.take() } else { None }
    };
    drop(retired);
}
