// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView's original typing editor, filter popup and result listener.

use super::{r, ListView, Result, ViewObject, ViewReadLoan, ViewReference, INVALID_POSITION};
use crate::{
    native_key_event::KeyEvent,
    native_layout_inflater::LayoutInflaterReference,
    native_popup_window::PopupWindow,
    native_spannable::{selection, Editable, PlainText, Text, TextChange, TextLease, TextWatcher},
    native_text_view::TextView,
    native_view::{ConstructorResources, ViewBinding},
    native_view_tree_observer::OnGlobalLayoutListener,
};
use native_application_abi::fields::CallbackSource;
use native_system_resources_client::ResourceReadError;
use crate::native_view::TextViewSuperclass;
use std::sync::{Arc, Weak};

const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;
pub(super) const TYPE_TEXT_FILTER: i32 = 0xb1;
const IME_FLAG_NO_EXTRACT_UI: i32 = 0x1000_0000;
const FILTER_GRAVITY: i32 = 0x50 | 0x01; // BOTTOM | CENTER_HORIZONTAL

pub(super) struct TextFilter {
    // Inward member: the list retains the real editor across hides and detaches.
    editor: ViewBinding,
    // The independently rooted popup exists only while its owner is attached.
    popup: Option<Arc<PopupWindow>>,
    layout: Option<Arc<dyn OnGlobalLayoutListener>>,
    layout_registered: bool,
    filtered: bool,
    animation: u32,
}

impl ListView {
    pub(super) fn is_text_filter_enabled(&self) -> bool {
        self.state().text_filter_enabled
    }

    pub(super) fn set_text_filter_enabled(&self, enabled: bool) {
        self.state().text_filter_enabled = enabled;
    }

    pub(super) fn has_text_filter(&self) -> bool {
        self.state().text_filter.as_ref().is_some_and(|filter| filter.filtered)
    }

    pub(super) fn is_filter_popup_hidden(&self) -> bool {
        self.state().filter_popup_hidden
    }

    fn visible_filter_popup(&self) -> Option<Arc<PopupWindow>> {
        let popup = self.state().text_filter.as_ref()?.popup.clone()?;
        popup.is_showing().then_some(popup)
    }

    pub(super) unsafe fn text_filter_editor(&self) -> Result<ViewReference> {
        let existing = self.state().text_filter.as_ref().map(|filter| filter.editor.clone());
        if let Some(editor) = existing {
            return editor.rooted();
        }
        let context = self.base.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let inflater = unsafe { context.layout_inflater_reference()? };
        let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&inflater) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let editor = unsafe {
            inflater.inflate(r::TYPING_FILTER, None, false, &ConstructorResources::framework())?
        };
        let receiver = editor.allocation()?;
        let owner = editor_owner(receiver.as_ref())?;
        editor.with_read(|read| unsafe {
            owner.set_raw_input_type(TYPE_TEXT_FILTER, read)?;
            owner.set_ime_options(IME_FLAG_NO_EXTRACT_UI, read)
        })?;
        owner.add_framework_text_watcher(Arc::new(Callbacks(self.same.clone())))?;
        self.state().text_filter = Some(Box::new(TextFilter {
            editor: editor.inward_binding(),
            popup: None,
            layout: None,
            layout_registered: false,
            filtered: false,
            animation: r::TYPING_FILTER_ANIMATION,
        }));
        Ok(editor)
    }

    pub(super) fn text_filter(&self) -> Result<Option<TextLease>> {
        if !self.is_text_filter_enabled() {
            return Ok(None);
        }
        self.current_filter_text()
    }

    pub(super) fn current_filter_text(&self) -> Result<Option<TextLease>> {
        let binding = self.state().text_filter.as_ref().map(|filter| filter.editor.clone());
        binding.map(|binding| current_editor_text(&binding.rooted()?)).transpose()
    }

    pub(super) fn is_filter_editor(&self, view: &ViewReference) -> bool {
        self.state().text_filter.as_ref().is_some_and(|filter| {
            Arc::ptr_eq(filter.editor.inherited_view(), view.view())
        })
    }

    pub(super) unsafe fn set_filter_text(&self, value: Option<&[u16]>) -> Result<()> {
        let Some(value) = value.filter(|value| !value.is_empty() && self.is_text_filter_enabled()) else {
            return Ok(());
        };
        let editor = unsafe { self.prepare_filter_popup(false)? };
        unsafe { set_editor_text(&editor, value)? };
        let text = current_editor_text(&editor)?;
        selection::set_selection(text.text().spannable().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?,
            value.len() as i32)?;
        if self.binding.adapter().as_deref().and_then(super::ListAdapter::filterable).is_some() {
            if let Some(filter) = self.state().text_filter.as_mut() {
                filter.filtered = true;
            }
            self.binding.clear_observer_saved_state()?;
        }
        Ok(())
    }

    pub(super) unsafe fn clear_text_filter(&self) -> Result<()> {
        if self.has_text_filter() {
            unsafe { set_editor_text(&self.text_filter_editor()?, &[])? };
            if let Some(filter) = self.state().text_filter.as_mut() {
                filter.filtered = false;
            }
            self.dismiss_filter_popup()?;
        }
        Ok(())
    }

    unsafe fn prepare_filter_popup(&self, animate: bool) -> Result<ViewReference> {
        let editor = unsafe { self.text_filter_editor()? };
        let popup = {
            let mut state = self.state();
            let filter = state.text_filter.as_mut().expect("typing editor initialized");
            if filter.layout.is_none() {
                filter.layout = Some(Arc::new(Callbacks(self.same.clone())));
            }
            filter.animation = if animate { r::TYPING_FILTER_ANIMATION } else { r::TYPING_FILTER_RESTORE_ANIMATION };
            filter.popup.clone().map(|popup| (popup, filter.animation))
        };
        if let Some((popup, animation)) = popup {
            popup.set_animation_style(animation as i32);
        }
        let source = self.base.view().reference()?;
        unsafe { self.attach_text_filter(&source)? };
        Ok(editor)
    }

    pub(super) unsafe fn attach_text_filter(&self, source: &ViewReference) -> Result<()> {
        let listener = {
            let state = self.state();
            state.text_filter.as_ref().filter(|filter| !filter.layout_registered)
                .and_then(|filter| filter.layout.clone())
        };
        if let Some(listener) = listener {
            let observer = unsafe { self.base.view().get_view_tree_observer_super(source)? };
            observer.add_global_layout_callback(listener)?;
            if let Some(filter) = self.state().text_filter.as_mut() {
                filter.layout_registered = true;
            }
        }
        Ok(())
    }

    pub(super) unsafe fn detach_text_filter(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        let (popup, listener) = {
            let mut state = self.state();
            let Some(filter) = state.text_filter.as_mut() else {
                return Ok(());
            };
            let listener = if std::mem::take(&mut filter.layout_registered) {
                filter.layout.clone()
            } else {
                None
            };
            (filter.popup.take(), listener)
        };
        let dismissal = if let Some(popup) = popup {
            let dismissed = unsafe { popup.dismiss() };
            dismissed.and(unsafe { popup.cancel_window_transitions() })
        } else {
            Ok(())
        };
        let unregister = if let Some(listener) = listener {
            let source = read.rooted()?;
            let observer = unsafe { self.base.view().get_view_tree_observer_super(&source)? };
            observer.remove_global_layout_callback(&listener)
        } else {
            Ok(())
        };
        dismissal.and(unregister)
    }

    pub(super) fn dismiss_filter_popup(&self) -> Result<()> {
        let popup = self.state().text_filter.as_ref().and_then(|filter| filter.popup.clone());
        if let Some(popup) = popup {
            unsafe { popup.dismiss()? };
        }
        Ok(())
    }

    pub(super) unsafe fn show_filter_popup(&self) -> Result<()> {
        let view = self.base.view();
        if !view.is_attached_to_window() || view.window_visibility()? != VISIBLE || self.state().is_detaching {
            return Ok(());
        }
        let editor = unsafe { self.prepare_filter_popup(true)? };
        let popup = self.state().text_filter.as_ref().and_then(|filter| filter.popup.clone());
        let popup = match popup {
            Some(popup) => popup,
            None => {
                let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let popup = unsafe { PopupWindow::for_list_text_filter(context.clone())? };
                unsafe { popup.set_content(Some(editor))? };
                let mut state = self.state();
                let filter = state.text_filter.as_mut().expect("typing editor initialized");
                popup.set_animation_style(filter.animation as i32);
                filter.popup = Some(popup.clone());
                popup
            }
        };
        unsafe { self.position_filter_popup(&popup)? };
        unsafe { self.base.check_focus(self) }
    }

    pub(super) unsafe fn reposition_visible_filter_popup(&self) -> Result<()> {
        if self.has_text_filter() && self.base.view().window_visibility()? == VISIBLE {
            if let Some(popup) = self.visible_filter_popup() {
                unsafe { self.position_filter_popup(&popup)? };
            }
        }
        Ok(())
    }

    unsafe fn position_filter_popup(&self, popup: &PopupWindow) -> Result<()> {
        let view = self.base.view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(ResourceReadError::into_callback_failure)?;
        let height = metrics.fields().height_pixels;
        let mut location = [0; 2];
        unsafe { view.location_on_screen(Some(&mut location))? };
        let [x, y] = location;
        let bottom = height.wrapping_sub(y).wrapping_sub(view.height())
            .wrapping_add((self.filter_density * 20.0) as i32);
        if popup.is_showing() {
            unsafe { popup.update_position(Some([x, bottom]), [-1, -1], false) }
        } else {
            unsafe { popup.show_at_location(&view.reference()?, FILTER_GRAVITY, [x, bottom]) }
        }
    }

    pub(super) unsafe fn filter_display_hint(&self, hint: i32) -> Result<()> {
        if hint == INVISIBLE {
            self.dismiss_filter_popup()?;
        } else if hint == VISIBLE && self.has_text_filter() && self.visible_filter_popup().is_none() {
            unsafe { self.show_filter_popup()? };
        }
        self.state().filter_popup_hidden = hint == INVISIBLE;
        Ok(())
    }

    pub(super) unsafe fn send_to_text_filter(&self, code: i32, count: i32, event: &KeyEvent) -> Result<bool> {
        if !self.is_text_filter_enabled() {
            return Ok(false);
        }
        let Some(adapter) = self.binding.adapter() else {
            return Ok(false);
        };
        let Some(filterable) = adapter.filterable() else {
            return Ok(false);
        };
        if filterable.get_filter()?.is_none() {
            return Ok(false);
        }
        match code {
            19..=23 | 66 | 160 => return Ok(false),
            4 | 111 => {
                if self.has_text_filter() && self.visible_filter_popup().is_some() {
                    if event.action() == 0 && event.repeat_count() == 0 {
                        let view = self.base.view();
                        if let Some(dispatch) = view.key_dispatcher_state() {
                            dispatch.start_tracking(event, Some(view.reference()?.object_token()?))?;
                        }
                        return Ok(true);
                    }
                    if event.action() == 1 && event.is_tracking() && !event.is_canceled() {
                        unsafe { set_editor_text(&self.text_filter_editor()?, &[])? };
                        return Ok(true);
                    }
                }
                return Ok(false);
            }
            62 if !self.has_text_filter() => return Ok(false),
            _ => {}
        }

        let editor = unsafe { self.prepare_filter_popup(true)? }.allocation()?;
        let unrepeated = (event.repeat_count() > 0).then(|| event.without_repeat());
        let first_event = unrepeated.as_deref().unwrap_or(event);
        match event.action() {
            0 => unsafe { editor.on_key_down(code, first_event) },
            1 => unsafe { editor.on_key_up(code, first_event) },
            2 => unsafe { editor.on_key_multiple(code, count, event) },
            _ => Ok(false),
        }
    }

    fn on_filter_text_changed(&self, text: &dyn Text) -> Result<()> {
        if !self.is_text_filter_enabled() {
            return Ok(());
        }
        unsafe { self.prepare_filter_popup(true)? };
        let length = text.len()?;
        let showing = self.visible_filter_popup().is_some();
        if !showing && length > 0 {
            unsafe { self.show_filter_popup()? };
            if let Some(filter) = self.state().text_filter.as_mut() {
                filter.filtered = true;
            }
        } else if showing && length == 0 {
            self.dismiss_filter_popup()?;
            if let Some(filter) = self.state().text_filter.as_mut() {
                filter.filtered = false;
            }
        }
        if let Some(adapter) = self.binding.adapter() {
            if let Some(filterable) = adapter.filterable() {
                let filter = filterable.get_filter()?.ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                    crate::native_view::declaration_name!("You cannot call onTextChanged with a non filterable adapter"),
                )))?;
                filter.filter_with_listener(Some(text), Some(Arc::new(Callbacks(self.same.clone()))))?;
            }
        }
        Ok(())
    }
}

fn editor_owner(receiver: &dyn ViewObject) -> Result<&TextView> {
    receiver.text_view_superclass()
        .filter(|owner| owner.autofill_is_edit_text())
        .map(|owner| owner.text_view_owner())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

fn current_editor_text(editor: &ViewReference) -> Result<TextLease> {
    let receiver = editor.allocation()?;
    editor_owner(receiver.as_ref())?.text()
}

unsafe fn set_editor_text(editor: &ViewReference, value: &[u16]) -> Result<()> {
    let receiver = editor.allocation()?;
    editor.with_read(|read| unsafe {
        editor_owner(receiver.as_ref())?
            .set_text_sequence_super(Some(PlainText::from_owned(value.to_vec()).rooted()), read)
    })
}

/// Each registration retains this exact callback and only a weak ListView.
struct Callbacks(Weak<ListView>);

impl TextWatcher for Callbacks {
    fn before_text_changed(&self, _text: &dyn Text, _change: TextChange) -> Result<()> {
        Ok(())
    }
    fn on_text_changed(&self, text: &dyn Text, _change: TextChange) -> Result<()> {
        if let Some(list) = self.0.upgrade() {
            list.on_filter_text_changed(text)?;
        }
        Ok(())
    }
    fn after_text_changed(&self, _text: &dyn Editable) -> Result<()> {
        Ok(())
    }
}

impl OnGlobalLayoutListener for Callbacks {
    fn capture_callback(&self) -> Result<Option<CallbackSource>> {
        self.0.upgrade().map(|list| list.observer_callback_source()).transpose()
    }
    unsafe fn on_global_layout(&self) -> Result<()> {
        if let Some(list) = self.0.upgrade() {
            if list.base.view().is_shown()? {
                if list.has_text_filter() && list.visible_filter_popup().is_none() && !list.is_filter_popup_hidden() {
                    unsafe { list.show_filter_popup()? };
                }
            } else {
                list.dismiss_filter_popup()?;
            }
        }
        Ok(())
    }
}

impl super::super::filter::FilterListener for Callbacks {
    fn on_filter_complete(&self, count: i32) -> Result<()> {
        if let Some(list) = self.0.upgrade() {
            if list.base.state().selected_position < 0 && count > 0 {
                list.state().resurrect_to_position = INVALID_POSITION;
                unsafe { list.resurrect_selection()? };
            }
        }
        Ok(())
    }
}
