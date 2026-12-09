// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuPopupHelper.java
//   Copyright (C) 2010 The Android Open Source Project

//! com/android/internal/view/menu/MenuPopupHelper.java and its dismissal handoff.
use super::{
    cascading_popup::CascadingMenuPopup,
    popup::{self, lock, Dismiss, Options, PresenterCallback},
    r,
    standard_popup::StandardMenuPopup,
    MenuBuilder, PopupMenu, Result,
};
use crate::{
    native_adapter::list_view::ListView,
    native_rect::Rect,
    native_view::{ViewContext, ViewReference, ViewWeakBinding},
    native_window_manager_impl::WindowManagerReference,
};
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone)]
enum Popup {
    Standard(Arc<StandardMenuPopup>),
    Cascade(Arc<CascadingMenuPopup>),
}

impl Popup {
    fn is_showing(&self) -> bool {
        match self {
            Self::Standard(popup) => popup.is_showing(),
            Self::Cascade(popup) => popup.is_showing(),
        }
    }

    fn set_force_show_icon(&self, force: bool) {
        match self {
            Self::Standard(popup) => popup.set_force_show_icon(force),
            Self::Cascade(popup) => popup.set_force_show_icon(force),
        }
    }

    fn set_callback(&self, callback: Option<Arc<dyn PresenterCallback>>) {
        match self {
            Self::Standard(popup) => popup.set_callback(callback),
            Self::Cascade(popup) => popup.set_callback(callback),
        }
    }

    fn set_anchor(&self, anchor: Option<ViewReference>) -> Result<()> {
        match self {
            Self::Standard(popup) => {
                popup.set_anchor(anchor);
                Ok(())
            }
            Self::Cascade(popup) => popup.set_anchor(anchor.ok_or_else(native_throwable_sdk::null_pointer_failure)?),
        }
    }

    fn set_gravity(&self, gravity: i32) -> Result<()> {
        match self {
            Self::Standard(popup) => {
                popup.update_options(|options| options.gravity = gravity);
                Ok(())
            }
            Self::Cascade(popup) => popup.set_gravity(gravity),
        }
    }

    fn update_options(&self, update: impl FnOnce(&mut Options)) {
        match self {
            Self::Standard(popup) => popup.update_options(update),
            Self::Cascade(popup) => popup.update_options(update),
        }
    }

    unsafe fn show(&self) -> Result<()> {
        match self {
            Self::Standard(popup) => unsafe { popup.show() },
            Self::Cascade(popup) => unsafe { popup.show() },
        }
    }

    unsafe fn dismiss(&self) -> Result<()> {
        match self {
            Self::Standard(popup) => unsafe { popup.dismiss() },
            Self::Cascade(popup) => unsafe { popup.dismiss() },
        }
    }

    fn list(&self) -> Option<Arc<ListView>> {
        match self {
            Self::Standard(popup) => popup.list(),
            Self::Cascade(popup) => popup.list(),
        }
    }
}

#[derive(Clone)]
enum DismissListener {
    External(Arc<Dismiss>),
    Parent(Weak<StandardMenuPopup>),
}

struct Fields {
    /// Anchor View / weak / resolve the next presentation / anchor update or helper drop.
    anchor: Option<ViewWeakBinding>,
    /// PopupMenu / weak / deliver source menu callbacks / host drop.
    host: Weak<PopupMenu>,
    force_icon: bool,
    gravity: i32,
    /// Presenter callback / shared / dispatch menu events / replacement or helper drop.
    callback: Option<Arc<dyn PresenterCallback>>,
    /// Dismiss target / external shared or parent weak / deliver retirement / helper drop.
    dismiss: Option<DismissListener>,
    /// Presenter / owned / cache from first access / dismissal or helper drop.
    current: Option<Popup>,
    opening: bool,
    /// Standard submenu helper / owned / keep the transferred dismissal chain live / dismissal or helper drop.
    submenu: Option<Arc<MenuPopupHelper>>,
}

pub(crate) struct MenuPopupHelper {
    /// This helper / weak / route window dismissal back to its owner / helper drop.
    same: Weak<Self>,
    /// Original Context / shared / resolve menu resources and windows / helper drop.
    context: Arc<dyn ViewContext>,
    /// MenuBuilder / shared / source of presented items / helper drop.
    menu: Arc<MenuBuilder>,
    overflow_only: bool,
    style: [u32; 2],
    fields: Mutex<Fields>,
}

impl MenuPopupHelper {
    pub(crate) fn new(
        context: Arc<dyn ViewContext>,
        menu: Arc<MenuBuilder>,
        anchor: Option<&ViewReference>,
        overflow_only: bool,
        style: [u32; 2],
    ) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            same: same.clone(),
            context,
            menu,
            overflow_only,
            style,
            fields: Mutex::new(Fields {
                anchor: anchor.map(|view| view.inward_binding().weak_binding()),
                host: Weak::new(),
                force_icon: false,
                gravity: 0x0080_0003,
                callback: None,
                dismiss: None,
                current: None,
                opening: false,
                submenu: None,
            }),
        })
    }

    pub(crate) fn set_anchor(&self, anchor: Option<&ViewReference>) {
        let member = anchor.map(|view| view.inward_binding().weak_binding());
        let retired = std::mem::replace(&mut lock(&self.fields).anchor, member);
        drop(retired);
    }

    pub(super) fn set_host(&self, host: Weak<PopupMenu>) {
        lock(&self.fields).host = host;
    }

    pub(crate) fn popup_menu(&self) -> Option<Arc<PopupMenu>> {
        lock(&self.fields).host.upgrade()
    }

    pub(crate) fn set_gravity(&self, gravity: i32) {
        lock(&self.fields).gravity = gravity;
    }

    pub(crate) fn gravity(&self) -> i32 {
        lock(&self.fields).gravity
    }

    pub(crate) fn set_force_show_icon(&self, force: bool) {
        let current = {
            let mut fields = lock(&self.fields);
            fields.force_icon = force;
            fields.current.clone()
        };
        if let Some(current) = current {
            current.set_force_show_icon(force);
        }
    }

    pub(crate) fn set_callback(&self, callback: Option<Arc<dyn PresenterCallback>>) {
        let (current, retired) = {
            let mut fields = lock(&self.fields);
            (
                fields.current.clone(),
                std::mem::replace(&mut fields.callback, callback.clone()),
            )
        };
        drop(retired);
        if let Some(current) = current {
            current.set_callback(callback);
        }
    }

    pub(crate) fn set_dismiss(&self, callback: Option<Arc<Dismiss>>) {
        let retired = std::mem::replace(&mut lock(&self.fields).dismiss,
            callback.map(DismissListener::External));
        drop(retired);
    }

    pub(super) fn set_submenu_parent(&self, parent: Weak<StandardMenuPopup>) {
        let retired = lock(&self.fields).dismiss.replace(DismissListener::Parent(parent));
        drop(retired);
    }

    pub(super) fn retain_submenu(&self, parent: &StandardMenuPopup, submenu: &Arc<Self>) -> bool {
        let retired = {
            let mut fields = lock(&self.fields);
            if !Self::owns_standard(&fields, parent) {
                return false;
            }
            fields.submenu.replace(submenu.clone())
        };
        drop(retired);
        true
    }

    fn owns_standard(fields: &Fields, popup: &StandardMenuPopup) -> bool {
        matches!(&fields.current, Some(Popup::Standard(current)) if std::ptr::eq(current.as_ref(), popup))
    }

    pub(super) fn standard_dismissed(&self, popup: &StandardMenuPopup, notify: bool) -> Result<()> {
        self.dismissed(notify, |fields| Self::owns_standard(fields, popup))
    }

    fn dismissed(&self, notify: bool, owns_popup: impl FnOnce(&Fields) -> bool) -> Result<()> {
        let (current, submenu, dismiss) = {
            let mut fields = lock(&self.fields);
            if !owns_popup(&fields) {
                return Ok(());
            }
            fields.opening = false;
            (
                fields.current.take(),
                fields.submenu.take(),
                fields.dismiss.clone(),
            )
        };
        let retired = (current, submenu);
        let result = match dismiss {
            Some(DismissListener::External(dismiss)) => dismiss(notify),
            Some(DismissListener::Parent(parent)) => parent.upgrade()
                .map_or(Ok(()), |parent| parent.finish_dismissal(notify)),
            _ => Ok(()),
        };
        drop(retired);
        result
    }

    fn current(&self) -> Option<Popup> {
        lock(&self.fields).current.clone()
    }

    pub(super) fn context(&self) -> &Arc<dyn ViewContext> {
        &self.context
    }

    pub(super) fn menu(&self) -> &Arc<MenuBuilder> {
        &self.menu
    }

    pub(super) fn anchor(&self) -> Result<Option<ViewReference>> {
        let member = lock(&self.fields).anchor.clone();
        member.and_then(|anchor| anchor.binding()).map(|anchor| anchor.rooted()).transpose()
    }

    /// # Safety
    /// The same menu Context and actual window anchor remain live on their owner.
    unsafe fn create_popup(&self) -> Result<Popup> {
        let reference = self
            .context
            .window_manager_reference()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = unsafe { WindowManagerReference::from_sdk_reference(&reference)? };
        let bounds = *lock(&manager.maximum_window_metrics()?.bounds());
        let resources = unsafe { popup::resources(self.context.as_ref())? };
        let minimum = crate::native_system_resources::ResourceReader::new(&resources)
            .dimension(r::CASCADE_MIN_WIDTH)
            .map_err(crate::native_system_resources::classify_resource_read_failure)
            .map_err(|error| error.into_callback_failure())?;
        let popup = if bounds.width().min(bounds.height()) >= minimum {
            let anchor = self.anchor()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let cascade = unsafe {
                CascadingMenuPopup::new(
                    self.same.clone(),
                    self.context.clone(),
                    anchor,
                    self.style,
                    self.overflow_only,
                )?
            };
            cascade.add_menu(self.menu.clone())?;
            Popup::Cascade(cascade)
        } else {
            Popup::Standard(unsafe {
                StandardMenuPopup::new(
                    self.same.clone(),
                    self.context.clone(),
                    self.menu.clone(),
                    self.anchor()?,
                    self.style,
                    self.overflow_only,
                )?
            })
        };
        if let Popup::Cascade(cascade) = &popup {
            let owner = self.same.clone();
            let cascade_identity = Arc::downgrade(cascade);
            cascade.set_dismiss(Arc::new(move |notify| {
                if let Some(owner) = owner.upgrade() {
                    owner.dismissed(notify, |fields| {
                        matches!(&fields.current, Some(Popup::Cascade(current))
                            if std::ptr::eq(Arc::as_ptr(current), cascade_identity.as_ptr()))
                    })?;
                }
                Ok(())
            }));
        }
        popup.set_anchor(self.anchor()?)?;
        let callback = lock(&self.fields).callback.clone();
        popup.set_callback(callback);
        let force = lock(&self.fields).force_icon;
        popup.set_force_show_icon(force);
        popup.set_gravity(self.gravity())?;
        Ok(popup)
    }

    /// Original getPopup publishes the presenter only after configuration succeeds.
    unsafe fn get_popup(&self) -> Result<Popup> {
        if let Some(popup) = self.current() {
            return Ok(popup);
        }
        let popup = unsafe { self.create_popup()? };
        let retired = lock(&self.fields).current.replace(popup.clone());
        drop(retired);
        Ok(popup)
    }

    /// # Safety
    /// Called on the UI owner with this menu, context and anchor alive.
    pub(crate) unsafe fn try_show(&self, offsets: Option<[i32; 2]>) -> Result<bool> {
        if self.is_showing() {
            return Ok(true);
        }
        {
            let mut fields = lock(&self.fields);
            // Row visibility and measurement can call show again before the
            // first presentation reaches the window manager.
            if fields.opening {
                return Ok(true);
            }
            fields.opening = true;
        }
        let opened = unsafe { self.open_popup(offsets) };
        lock(&self.fields).opening = false;
        opened
    }

    unsafe fn open_popup(&self, offsets: Option<[i32; 2]>) -> Result<bool> {
        let Some(_anchor) = self.anchor()? else {
            return Ok(false);
        };
        let popup = unsafe { self.get_popup()? };
        popup.update_options(|options| options.title = offsets.is_some());
        if let Some([mut x, y]) = offsets {
            let anchor = self.anchor()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let gravity = self.gravity();
            if crate::native_view_gravity::absolute(gravity, anchor.view().layout_direction()? == 1)
                & 7
                == 5
            {
                x = x.wrapping_sub(anchor.view().width());
            }
            popup.update_options(|options| options.offsets = Some([x, y]));
            let resources = unsafe { popup::resources(self.context.as_ref())? };
            let density = crate::native_system_resources::density_for_resources(&resources)
                .map_err(|error| error.into_callback_failure())?;
            let half = (48.0 * density / 2.0) as i32;
            popup.update_options(|options| options.epicenter = Some(Rect {
                left: x.wrapping_sub(half),
                top: y.wrapping_sub(half),
                right: x.wrapping_add(half),
                bottom: y.wrapping_add(half),
            }));
        }
        unsafe { popup.show()? };
        Ok(true)
    }

    /// # Safety
    /// The live menu owner retains the same View hierarchy through callbacks.
    pub(crate) unsafe fn show(&self) -> Result<()> {
        if unsafe { self.try_show(None)? } {
            return Ok(());
        }
        Err(native_throwable_sdk::illegal_state_message(Some(
            crate::native_view::declaration_name!(
                "MenuPopupHelper cannot be used without an anchor"
            ),
        )))
    }

    pub(crate) fn is_showing(&self) -> bool {
        self.current().is_some_and(|popup| popup.is_showing())
    }

    /// # Safety
    /// The same hierarchy and Java-equivalent callback recipients survive dismissal.
    pub(crate) unsafe fn dismiss(&self) -> Result<()> {
        if let Some(popup) = self.current().filter(|popup| popup.is_showing()) {
            unsafe { popup.dismiss()? };
        }
        Ok(())
    }

    pub(crate) fn list(&self) -> Option<Arc<ListView>> {
        self.current()
            .filter(|popup| popup.is_showing())
            .and_then(|popup| popup.list())
    }
}
