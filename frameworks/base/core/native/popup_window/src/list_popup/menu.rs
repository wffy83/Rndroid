// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/MenuPopupWindow.java
//   Copyright (C) 2015 The Android Open Source Project

//! MenuPopupWindow is the menu specialization of the original ListPopupWindow.
use super::{Anchor, ContextOwnership, DropDownKind, ListPopupWindow, Result};
use crate::{
    native_adapter::{
        list_view::{ListView, MenuHoverListener},
        ItemClickListener, ListAdapter,
    },
    native_menu::{MenuBuilder, MenuItem},
    native_rect::Rect,
    native_transition::Transition,
    native_view::{ConstructorResources, ViewContext, ViewReference},
};
use native_system_resources_client::XmlResourceParser;
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub(crate) struct MenuPopupWindow {
    window: Arc<ListPopupWindow>,
}

impl MenuPopupWindow {
    /// # Safety
    /// A live menu Context and parser stay on the original window owner.
    pub(crate) unsafe fn new(
        context: Arc<dyn ViewContext>,
        parser: Option<&mut XmlResourceParser>,
        style: [u32; 2],
    ) -> Result<Self> {
        let window = unsafe {
            ListPopupWindow::new_with_kind(context, parser, style, DropDownKind::Menu(None), ContextOwnership::Standalone)?
        };
        Ok(Self { window })
    }

    pub(crate) fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.window, &other.window)
    }

    pub(crate) fn list(&self) -> Option<Arc<ListView>> {
        self.window.list()
    }

    pub(crate) fn is_showing(&self) -> bool {
        self.window.popup.is_showing()
    }

    pub(crate) fn is_modal(&self) -> bool {
        self.window.fields().modal
    }

    pub(crate) fn set_modal(&self, modal: bool) {
        self.window.fields().modal = modal;
        self.window.popup.state().options.focusable = modal;
    }

    pub(crate) fn set_anchor(&self, anchor: Option<ViewReference>) {
        let retired = std::mem::replace(&mut self.window.fields().anchor, anchor.map(Anchor::Menu));
        drop(retired);
    }

    pub(crate) fn set_dropdown_gravity(&self, gravity: i32) {
        self.window.fields().gravity = gravity;
    }

    pub(crate) fn set_adapter(&self, adapter: Arc<dyn ListAdapter>) -> Result<()> {
        self.window.set_adapter(Some(adapter))
    }

    pub(crate) fn set_on_item_click(&self, callback: Option<Arc<dyn ItemClickListener>>) {
        let retired = std::mem::replace(&mut self.window.fields().item_click, callback);
        drop(retired);
    }

    pub(crate) fn set_on_dismiss(&self, callback: Option<Arc<super::super::DismissListener>>) {
        let retired = std::mem::replace(&mut self.window.popup.state().dismiss_listener, callback);
        drop(retired);
    }

    pub(crate) fn set_overlap_anchor(&self, overlap: bool) {
        self.window.set_overlap_anchor(overlap);
    }

    pub(crate) fn set_animation_style(&self, style: i32) {
        self.window.popup.state().options.animation_style = style;
    }

    pub(crate) fn set_input_method_not_needed(&self) {
        self.window.popup.state().options.input_method_mode = super::INPUT_METHOD_NOT_NEEDED;
    }

    pub(crate) fn set_epicenter(&self, epicenter: Option<Rect>) {
        self.window.fields().epicenter = epicenter;
    }

    pub(crate) fn set_horizontal_offset(&self, offset: i32) {
        self.window.fields().offsets[0] = offset;
    }

    pub(crate) fn set_vertical_offset(&self, offset: i32) {
        let mut fields = self.window.fields();
        fields.offsets[1] = offset;
        fields.vertical_offset_set = true;
    }

    pub(crate) fn offsets(&self) -> [i32; 2] {
        let fields = self.window.fields();
        [
            fields.offsets[0],
            if fields.vertical_offset_set {
                fields.offsets[1]
            } else {
                0
            },
        ]
    }

    /// # Safety
    /// Background and originating View Context are live on the owner.
    pub(crate) unsafe fn set_content_width(&self, width: i32) -> Result<()> {
        unsafe { self.window.set_content_width(width) }
    }

    /// # Safety
    /// Menu, window and originating UI Context remain retained on the owner.
    pub(crate) unsafe fn show(&self) -> Result<()> {
        unsafe { self.window.show() }
    }

    /// # Safety
    /// The actual window and owner thread survive its removal and listener callbacks.
    pub(crate) unsafe fn dismiss(&self) -> Result<()> {
        unsafe { self.window.dismiss() }
    }

    pub(crate) fn set_enter_transition(&self, transition: Option<Arc<Transition>>) {
        let previous =
            std::mem::replace(&mut self.window.popup.state().enter_transition, transition);
        drop(previous);
    }

    pub(crate) fn set_exit_transition(&self, transition: Option<Arc<Transition>>) {
        let previous =
            std::mem::replace(&mut self.window.popup.state().exit_transition, transition);
        drop(previous);
    }

    pub(crate) fn set_touch_modal(&self, touch_modal: bool) {
        self.window.popup.state().options.not_touch_modal = !touch_modal;
    }

    pub(crate) fn retain_owner_on_show(&self, owner: &Weak<crate::native_menu::MenuPopupHelper>) {
        self.window.popup.state().menu_owner = Some(owner.clone());
    }

    pub(crate) fn set_hover_listener(&self, hover: Option<Weak<dyn MenuHoverListener>>) {
        let retired = match &mut self.window.fields().kind {
            DropDownKind::Menu(listener) => std::mem::replace(listener, hover),
            DropDownKind::List => unreachable!("MenuPopupWindow owns a menu list"),
        };
        drop(retired);
    }
}

impl ListPopupWindow {
    pub(super) unsafe fn menu_dropdown(&self, hijack_focus: bool) -> Result<Arc<ListView>> {
        let receiver: Arc<dyn MenuHoverListener> = self.same.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe {
            ListView::new_menu_dropdown(
                self.context.clone(),
                &ConstructorResources::framework(),
                hijack_focus,
                Arc::downgrade(&receiver),
            )
        }
    }

    fn menu_hover_listener(&self) -> Option<Arc<dyn MenuHoverListener>> {
        match &self.fields().kind {
            DropDownKind::Menu(listener) => listener.as_ref().and_then(Weak::upgrade),
            DropDownKind::List => None,
        }
    }
}

impl MenuHoverListener for ListPopupWindow {
    fn enter(&self, menu: &Arc<MenuBuilder>, item: &Arc<MenuItem>) -> Result<()> {
        if let Some(listener) = self.menu_hover_listener() {
            listener.enter(menu, item)?;
        }
        Ok(())
    }

    fn exit(&self, menu: &Arc<MenuBuilder>, item: &Arc<MenuItem>) -> Result<()> {
        if let Some(listener) = self.menu_hover_listener() {
            listener.exit(menu, item)?;
        }
        Ok(())
    }
}
