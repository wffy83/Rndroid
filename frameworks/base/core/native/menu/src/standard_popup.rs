// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/StandardMenuPopup.java
//   Copyright (C) 2015 The Android Open Source Project

//! The standard menu presenter shows one anchored menu at a time.
use super::{
    adapter::MenuAdapter,
    popup::{
        self, lock, popup_presenter_methods, AnchorWatch, Options, PopupCallbacks,
        PresenterCallback,
    },
    popup_helper::MenuPopupHelper,
    r, MenuBuilder, Presenter, Result,
};
use crate::{
    native_adapter::{list_view::ListView, ListAdapter},
    native_popup_window::MenuPopupWindow,
    native_view::{ViewContext, ViewObject, ViewReference},
};
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
struct Fields {
    /// Anchor View / shared / resolve gravity and subsequent presentations / replacement or presenter drop.
    anchor: Option<ViewReference>,
    /// Showing anchor / shared / observe the current window and anchor its submenu / dismissal or failed show.
    shown_anchor: Option<ViewReference>,
    dismissed: bool,
    width: Option<i32>,
    options: Options,
    /// Presenter callback / shared / notify menu and submenu lifecycle / replacement or presenter drop.
    callback: Option<Arc<dyn PresenterCallback>>,
    dismiss_transferred: bool,
}

pub(super) struct StandardMenuPopup {
    /// This presenter / weak / complete callbacks issued by this menu / presenter drop.
    same: Weak<Self>,
    /// MenuBuilder / shared / present items and dispatch closure / presenter drop.
    menu: Arc<MenuBuilder>,
    /// Context / shared / resolve resources, themed rows and submenus / presenter drop.
    context: Arc<dyn ViewContext>,
    overflow_only: bool,
    style: [u32; 2],
    maximum_width: i32,
    /// Menu adapter / owned / bind this menu's rows / presenter and list release.
    adapter: Arc<MenuAdapter>,
    /// MenuPopupWindow / owned / display this menu / presenter drop.
    popup: MenuPopupWindow,
    /// Anchor registration / owned / observe layout and attachment / dismissal or failed show.
    watch: Arc<AnchorWatch>,
    /// Listener callbacks / shared / route layout and key events / registration and window retirement.
    callbacks: Arc<PopupCallbacks>,
    /// MenuPopupHelper / weak / release this presenter or transfer its dismissal / helper drop.
    owner: Weak<MenuPopupHelper>,
    fields: Mutex<Fields>,
}

impl StandardMenuPopup {
    pub(super) unsafe fn new(
        owner: Weak<MenuPopupHelper>,
        context: Arc<dyn ViewContext>,
        menu: Arc<MenuBuilder>,
        anchor: Option<ViewReference>,
        style: [u32; 2],
        overflow_only: bool,
    ) -> Result<Arc<Self>> {
        let inflater = unsafe { popup::inflater(context.as_ref())? };
        let adapter =
            MenuAdapter::new_menu_adapter(menu.clone(), inflater, overflow_only, r::POPUP_ITEM)?;
        let maximum_width = unsafe { popup::menu_max_width(context.as_ref())? };
        let window = unsafe { MenuPopupWindow::new(context.clone(), None, style)? };
        let presenter = Arc::new_cyclic(|same| Self {
            same: same.clone(),
            menu: menu.clone(),
            context,
            overflow_only,
            style,
            maximum_width,
            adapter,
            popup: window,
            watch: Arc::new(AnchorWatch::default()),
            callbacks: Arc::new(PopupCallbacks::Standard(same.clone())),
            owner,
            fields: Mutex::new(Fields { anchor, ..Fields::default() }),
        });
        let registration: Arc<dyn Presenter> = presenter.clone();
        menu.add_presenter(&registration, &presenter.context)?;
        Ok(presenter)
    }

    pub(super) fn set_anchor(&self, anchor: Option<ViewReference>) {
        let retired = std::mem::replace(&mut lock(&self.fields).anchor, anchor);
        drop(retired);
    }

    pub(super) fn update_options(&self, update: impl FnOnce(&mut Options)) {
        update(&mut lock(&self.fields).options);
    }

    pub(super) fn set_force_show_icon(&self, force: bool) {
        self.adapter.set_force_show_icon(force);
    }

    pub(super) fn set_callback(&self, callback: Option<Arc<dyn PresenterCallback>>) {
        let retired = std::mem::replace(&mut lock(&self.fields).callback, callback);
        drop(retired);
    }

    pub(super) fn is_showing(&self) -> bool {
        !lock(&self.fields).dismissed && self.popup.is_showing()
    }

    pub(super) fn list(&self) -> Option<Arc<ListView>> {
        self.popup.list()
    }

    pub(super) unsafe fn show(&self) -> Result<()> {
        if self.is_showing() {
            return Ok(());
        }
        let anchor = {
            let mut fields = lock(&self.fields);
            let anchor = fields
                .anchor
                .clone()
                .filter(|_| !fields.dismissed)
                .ok_or_else(|| {
                    native_throwable_sdk::illegal_state_message(Some(
                        crate::native_view::declaration_name!(
                            "StandardMenuPopup cannot be used without an anchor"
                        ),
                    ))
                })?;
            fields.shown_anchor = Some(anchor.clone());
            anchor
        };
        let owner = self.same.clone();
        self.popup.retain_owner_on_show(&self.owner);
        self.popup.set_on_dismiss(Some(Arc::new(move || {
            if let Some(owner) = owner.upgrade() {
                unsafe { owner.on_dismiss()? };
            }
            Ok(())
        })));
        popup::install_click(&self.popup);
        let result = unsafe { self.show_window(&anchor) };
        if let Err(error) = result {
            self.popup.set_on_dismiss(None);
            let _ = unsafe { self.popup.dismiss() };
            let _ = unsafe { self.watch.remove(Some(&anchor)) };
            lock(&self.fields).shown_anchor.take();
            return Err(error);
        }
        Ok(())
    }

    unsafe fn show_window(&self, anchor: &ViewReference) -> Result<()> {
        let adapter: Arc<dyn ListAdapter> = self.adapter.clone();
        self.popup.set_adapter(adapter)?;
        self.popup.set_modal(true);
        unsafe { self.watch.install(anchor, &self.callbacks)? };
        self.popup.set_anchor(Some(anchor.clone()));
        let gravity = lock(&self.fields).options.gravity;
        self.popup.set_dropdown_gravity(gravity);
        let width = lock(&self.fields).width;
        let width = if let Some(width) = width {
            width
        } else {
            let width = unsafe {
                popup::measure_individual_menu_width(
                    self.adapter.as_ref(),
                    None,
                    &self.context,
                    self.maximum_width,
                )?
            };
            lock(&self.fields).width = Some(width);
            width
        };
        unsafe { self.popup.set_content_width(width)? };
        self.popup.set_input_method_not_needed();
        let options = lock(&self.fields).options.clone();
        self.popup.set_epicenter(options.epicenter);
        if let Some([x, y]) = options.offsets {
            self.popup.set_horizontal_offset(x);
            self.popup.set_vertical_offset(y);
        }
        unsafe { self.popup.show()? };
        let list = self
            .list()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        list.inherited_view()
            .set_framework_key_listener(self.callbacks.clone());
        let show_title = lock(&self.fields).options.title;
        if show_title && self.menu.header_title().is_some() {
            let inflater = unsafe { popup::inflater(self.context.as_ref())? };
            unsafe {
                popup::add_title(&list, &self.menu, &inflater, false)?;
                self.popup.show()?;
            }
        }
        Ok(())
    }

    pub(super) fn global_layout(&self) -> Result<()> {
        if self.is_showing() && !self.popup.is_modal() {
            let anchor = lock(&self.fields).shown_anchor.clone();
            if anchor
                .map(|anchor| anchor.view().is_shown())
                .transpose()?
                .unwrap_or(false)
            {
                unsafe { self.popup.show()? };
            } else {
                unsafe { self.dismiss()? };
            }
        }
        Ok(())
    }

    pub(super) unsafe fn dismiss(&self) -> Result<()> {
        if self.is_showing() {
            unsafe { self.popup.dismiss()? };
        }
        Ok(())
    }

    unsafe fn on_dismiss(&self) -> Result<()> {
        lock(&self.fields).dismissed = true;
        let close = self.menu.close(true);
        let release = unsafe { self.watch.remove(None) };
        let (anchor, transferred) = {
            let mut fields = lock(&self.fields);
            (fields.shown_anchor.take(), fields.dismiss_transferred)
        };
        drop(anchor);
        let closed = close.and(release);
        if transferred {
            return closed;
        }
        let finished = self.finish_dismissal(closed.is_ok());
        closed.and(finished)
    }

    pub(super) fn finish_dismissal(&self, notify: bool) -> Result<()> {
        self.owner.upgrade().map_or(Ok(()), |owner| owner.standard_dismissed(self, notify))
    }
}

impl Presenter for StandardMenuPopup {
    popup_presenter_methods!();

    fn update_menu_view(&self, _structure_changed: bool) -> Result<()> {
        lock(&self.fields).width = None;
        self.adapter.notify_data_set_changed()
    }

    fn submenu_selected(&self, submenu: &Arc<MenuBuilder>) -> Result<bool> {
        if !submenu.has_visible_items()? {
            return Ok(false);
        }
        let Some(owner) = self.owner.upgrade() else {
            return Ok(false);
        };
        let shown = {
            let fields = lock(&self.fields);
            if fields.dismiss_transferred || fields.dismissed {
                return Ok(false);
            }
            fields.shown_anchor.clone()
        };
        let next = MenuPopupHelper::new(
            self.context.clone(),
            submenu.clone(),
            shown.as_ref(),
            self.overflow_only,
            self.style,
        );
        let host = owner.popup_menu();
        if let Some(host) = &host {
            next.set_host(Arc::downgrade(host));
        }
        let callback = lock(&self.fields).callback.clone();
        next.set_callback(callback);
        next.set_force_show_icon(unsafe { popup::should_preserve_icon_spacing(submenu)? });
        // Item visibility and Drawable callbacks can dismiss this window.
        // Transfer dismissal only while this presenter still owns it.
        next.set_submenu_parent(self.same.clone());
        {
            let mut fields = lock(&self.fields);
            if fields.dismiss_transferred || fields.dismissed {
                return Ok(false);
            }
            fields.dismiss_transferred = true;
        }
        let opened = (|| {
            self.menu.close(false)?;
            let [mut x, y] = self.popup.offsets();
            let (anchor, gravity) = {
                let fields = lock(&self.fields);
                (fields.anchor.clone(), fields.options.gravity)
            };
            let anchor = anchor.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let rtl = anchor.view().layout_direction()? == 1;
            if crate::native_view_gravity::absolute(gravity, rtl) & 7 == 5 {
                x = x.wrapping_add(anchor.view().width());
            }
            unsafe { next.try_show(Some([x, y])) }
        })();
        if !matches!(opened, Ok(true)) {
            // An unopened replacement never delivers OnDismiss. Retire the closed
            // chain internally, or return responsibility to its still live presenter.
            let mut fields = lock(&self.fields);
            if fields.dismissed {
                drop(fields);
                let retired = self.finish_dismissal(false);
                return opened.and(retired.map(|()| false));
            }
            fields.dismiss_transferred = false;
            return opened;
        }
        if !owner.retain_submenu(self, &next) {
            unsafe { next.dismiss()? };
            return Ok(false);
        }
        drop(host);
        let callback = lock(&self.fields).callback.clone();
        if let Some(callback) = callback {
            callback.submenu_opened(Some(submenu))?;
        }
        Ok(true)
    }

    fn close_menu(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        if std::ptr::eq(menu, self.menu.as_ref()) {
            unsafe { self.dismiss()? };
            let callback = lock(&self.fields).callback.clone();
            if let Some(callback) = callback {
                callback.menu_closed(menu, all)?;
            }
        }
        Ok(())
    }
}
