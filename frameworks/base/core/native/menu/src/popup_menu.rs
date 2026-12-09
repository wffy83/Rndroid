// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupMenu.java
//   Copyright (C) 2010 The Android Open Source Project

//! The APP-facing PopupMenu composes the original Menu and MenuPopupHelper.
use super::{
    inflater::MenuInflater,
    sdk::declarations_sdk::DeclaredMenuOwner,
    item::ClickListener,
    popup::lock,
    r, Callback, MenuBuilder, MenuItem, MenuPopupHelper, Result,
};
use crate::{
    native_adapter::list_view::ListView,
    native_popup_window::ForwardingListener,
    native_view::{ViewContext, ViewReference},
};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub(crate) type DismissListener = dyn Fn(&PopupMenu) -> Result<()> + Send + Sync;

#[derive(Default)]
struct Listeners {
    /// Item click listener / shared / dispatch selections from this menu / replacement or popup drop.
    click: Option<Arc<ClickListener>>,
    /// Dismiss listener / shared / notify this popup's closure / replacement or popup drop.
    dismiss: Option<Arc<DismissListener>>,
}

pub(crate) struct PopupMenu {
    /// This popup / weak / route menu and window callbacks / popup drop.
    same: Weak<Self>,
    /// Drag listener / owned / forward input from the original anchor / popup drop.
    /// The outward touch handle owns this popup; the cached listener points back weakly.
    drag: OnceLock<Arc<ForwardingListener>>,
    /// APP declarations / shared / resolve menu XML names / popup and its independent inflaters drop.
    declared: Option<DeclaredMenuOwner>,
    /// Popup helper / owned / retain the context, menu and currently active presenter / popup drop.
    popup: Arc<MenuPopupHelper>,
    listeners: Mutex<Listeners>,
}

impl PopupMenu {
    /// # Safety
    /// The original Context, anchor and their APP image remain live on their owner.
    pub(crate) unsafe fn new(
        context: Arc<dyn ViewContext>,
        anchor: Option<&ViewReference>,
        gravity: i32,
        style: Option<[u32; 2]>,
        declared: Option<DeclaredMenuOwner>,
    ) -> Result<Arc<Self>> {
        let menu = unsafe { MenuBuilder::new(context.clone())? };
        let style = style.unwrap_or([r::POPUP_MENU_STYLE, 0]);
        let helper = MenuPopupHelper::new(context, menu, anchor, false, style);
        helper.set_gravity(gravity);
        let popup = Arc::new_cyclic(|same| Self {
            same: same.clone(),
            drag: OnceLock::new(),
            declared,
            popup: helper,
            listeners: Mutex::default(),
        });
        let owner = Arc::downgrade(&popup);
        popup.popup.set_host(owner.clone());
        popup
            .menu()
            .set_callback(Some(Arc::new(MenuCallback(owner.clone()))));
        popup.popup.set_dismiss(Some(Arc::new(move |notify| {
            if !notify {
                return Ok(());
            }
            let Some(owner) = owner.upgrade() else {
                return Ok(());
            };
            let listener = lock(&owner.listeners).dismiss.clone();
            if let Some(listener) = listener {
                listener(&owner)?;
            }
            Ok(())
        })));
        Ok(popup)
    }

    pub(super) fn own_reference(&self) -> Result<Arc<Self>> {
        self.same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn anchor(&self) -> Result<Option<ViewReference>> {
        self.popup.anchor()
    }

    pub(super) unsafe fn prepare_drag_listener(&self) -> Result<ViewReference> {
        let source = self
            .anchor()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.drag.get().is_none() {
            let listener = unsafe { ForwardingListener::new_menu(self.same.clone(), &source)? };
            let _ = self.drag.set(listener);
        }
        Ok(source)
    }

    pub(crate) fn drag_listener(&self) -> Option<&ForwardingListener> {
        self.drag.get().map(Arc::as_ref)
    }

    pub(crate) fn menu(&self) -> &Arc<MenuBuilder> {
        self.popup.menu()
    }

    pub(crate) fn menu_inflater(&self) -> MenuInflater {
        MenuInflater::new(self.popup.context().clone(), self.declared.clone())
    }

    /// # Safety
    /// This Context and the declared application owner are retained on their Looper.
    pub(crate) unsafe fn inflate(&self, resource: u32) -> Result<()> {
        unsafe { self.menu_inflater().inflate(resource, Some(self.menu())) }
    }

    /// # Safety
    /// This PopupMenu and the original anchor and Context remain live on their owner.
    pub(crate) unsafe fn show(&self) -> Result<()> {
        unsafe { self.popup.show() }
    }

    /// # Safety
    /// Keep the original popup window and callbacks retained on their owner.
    pub(crate) unsafe fn dismiss(&self) -> Result<()> {
        unsafe { self.popup.dismiss() }
    }

    pub(crate) fn set_gravity(&self, gravity: i32) {
        self.popup.set_gravity(gravity);
    }

    pub(crate) fn gravity(&self) -> i32 {
        self.popup.gravity()
    }

    pub(crate) fn set_on_item_click(&self, listener: Option<Arc<ClickListener>>) {
        let retired = std::mem::replace(&mut lock(&self.listeners).click, listener);
        drop(retired);
    }

    pub(crate) fn set_on_dismiss(&self, listener: Option<Arc<DismissListener>>) {
        let retired = std::mem::replace(&mut lock(&self.listeners).dismiss, listener);
        drop(retired);
    }

    pub(crate) fn set_force_show_icon(&self, force: bool) {
        self.popup.set_force_show_icon(force);
    }

    pub(crate) fn menu_list(&self) -> Option<Arc<ListView>> {
        self.popup.list()
    }
}

struct MenuCallback(Weak<PopupMenu>);

impl Callback for MenuCallback {
    fn item_selected(&self, _menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool> {
        let Some(owner) = self.0.upgrade() else {
            return Ok(false);
        };
        let listener = lock(&owner.listeners).click.clone();
        listener.map_or(Ok(false), |listener| listener(item))
    }

    fn mode_changed(&self, _menu: &MenuBuilder) -> Result<()> {
        Ok(())
    }
}
