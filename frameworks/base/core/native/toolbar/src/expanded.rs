// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/app/ToolbarActionBar.java
//   Copyright (C) 2014 The Android Open Source Project

//! The Toolbar-owned presenter for expanded action views.
use super::{
    Toolbar, ToolbarLayoutParams, GRAVITY_START, GRAVITY_VERTICAL_MASK, VIEW_TYPE_EXPANDED,
};
use crate::{
    native_abs_saved_state::{SavedState, SavedStateLease},
    native_image_view::ImageView,
    native_menu::{MenuBuilder, MenuItem, Presenter},
    native_view::{
        ConstructorResources, ImageViewSuperclass, OnClickListener, ViewContext, ViewObject,
        ViewReference,
    },
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, PoisonError, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

pub(super) struct ExpandedActionViewMenuPresenter {
    toolbar: Weak<Toolbar>,
    fields: Mutex<(Weak<MenuBuilder>, Option<Arc<MenuItem>>)>,
}

impl ExpandedActionViewMenuPresenter {
    pub(super) fn new(toolbar: Weak<Toolbar>) -> Arc<Self> {
        Arc::new(Self {
            toolbar,
            fields: Mutex::new((Weak::new(), None)),
        })
    }

    pub(super) fn item(&self) -> Option<Arc<MenuItem>> {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .clone()
    }

    pub(super) fn init_menu(&self, menu: Option<&MenuBuilder>) -> Result<()> {
        let (previous, item) = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let (Some(previous), Some(item)) = (previous.upgrade(), item) {
            previous.collapse(&item)?;
        }
        let menu = menu.map(MenuBuilder::own_reference).transpose()?;
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).0 =
            menu.as_ref().map_or_else(Weak::new, Arc::downgrade);
        Ok(())
    }
}

impl Presenter for ExpandedActionViewMenuPresenter {
    fn init_for_menu(&self, _context: &Arc<dyn ViewContext>, menu: &MenuBuilder) -> Result<()> {
        self.init_menu(Some(menu))
    }

    fn update_menu_view(&self, _changed: bool) -> Result<()> {
        let (menu, item) = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(item) = item {
            if menu.upgrade().is_none_or(|menu| !menu.contains_direct_item(&item)) {
                self.collapse(&item)?;
            }
        }
        Ok(())
    }

    fn flag_action_items(&self) -> Result<bool> {
        Ok(false)
    }
    fn submenu_selected(&self, _submenu: &Arc<MenuBuilder>) -> Result<bool> {
        Ok(false)
    }
    fn close_menu(&self, _menu: &MenuBuilder, _all: bool) -> Result<()> {
        Ok(())
    }
    fn id(&self) -> i32 {
        0
    }
    fn save_instance_state(&self) -> Result<Option<SavedState>> {
        Ok(None)
    }
    fn restore_instance_state(&self, _state: &SavedStateLease) -> Result<()> {
        Ok(())
    }

    fn expand_item(&self, _menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool> {
        let Some(toolbar) = self.toolbar.upgrade() else {
            return Ok(false);
        };
        let collapse = unsafe { toolbar.ensure_collapse_button()? };
        if !toolbar.is_child(&collapse.inherited_view())? {
            unsafe { toolbar.group.add_view_default(Some(collapse))?; }
        }
        let action = item.action_view()?;
        let previous = std::mem::replace(&mut toolbar.fields.lock()
            .unwrap_or_else(PoisonError::into_inner).expanded_action_view, action);
        drop(previous);
        let previous = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .replace(item.clone());
        drop(previous);
        let action = toolbar.expanded_action()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !toolbar.is_child(action.view())? {
            action.view().set_layout_params(Some(toolbar.expanded_child_params()))?;
            let current = toolbar.expanded_action()?;
            let allocation = current.as_ref().map(ViewReference::allocation).transpose()?;
            unsafe { toolbar.group.add_view_default(allocation)?; }
        }
        unsafe {
            toolbar.hide_children_for_expansion()?;
        }
        toolbar.group.view().request_layout()?;
        item.set_action_view_expanded(true)?;
        if let Some(action) = toolbar.expanded_action()? {
            unsafe { action.view().dispatch_collapsible_action_view(true)?; }
        }
        Ok(true)
    }

    fn collapse_item(&self, _menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool> {
        self.collapse(item)
    }
}

impl ExpandedActionViewMenuPresenter {
    fn collapse(&self, item: &Arc<MenuItem>) -> Result<bool> {
        let Some(toolbar) = self.toolbar.upgrade() else {
            return Ok(false);
        };
        if let Some(action) = toolbar.expanded_action()? {
            unsafe { action.view().dispatch_collapsible_action_view(false)?; }
        }
        // The callback can synchronously change the Toolbar's expanded child.
        if let Some(action) = toolbar.expanded_action()? {
            unsafe { toolbar.group.remove_view(Some(action.allocation()?), None, Some(&action))?; }
        }
        let collapse = toolbar.fields.lock().unwrap_or_else(PoisonError::into_inner).collapse_button.clone();
        if let Some(collapse) = collapse {
            unsafe {
                toolbar.group.remove_view(Some(collapse), None, None)?;
            }
        }
        let retired = toolbar
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .expanded_action_view
            .take();
        drop(retired);
        unsafe {
            toolbar.restore_hidden_children()?;
        }
        let retired = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .take();
        drop(retired);
        toolbar.group.view().request_layout()?;
        item.set_action_view_expanded(false)?;
        Ok(true)
    }
}

struct CollapseClick(Weak<Toolbar>);

impl OnClickListener for CollapseClick {
    fn source_root(&self) -> Result<Option<native_application_abi::Reference>> {
        Ok(None)
    }
    unsafe fn on_click(&self, _view: &ViewReference) -> Result<()> {
        if let Some(toolbar) = self.0.upgrade() {
            toolbar.collapse_action_view()?;
        }
        Ok(())
    }
}

impl Toolbar {
    fn expanded_menu_item(&self) -> Option<Arc<MenuItem>> {
        let presenter = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .expanded_presenter
            .clone();
        presenter.and_then(|presenter| presenter.item())
    }

    pub(super) fn has_expanded_action_view(&self) -> bool {
        self.expanded_menu_item().is_some()
    }

    pub(crate) fn collapse_action_view(&self) -> Result<bool> {
        if let Some(item) = self.expanded_menu_item() {
            item.collapse_action_view()?;
            return Ok(true);
        }
        Ok(false)
    }

    unsafe fn ensure_collapse_button(&self) -> Result<Arc<ImageView>> {
        let style = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(previous) = &fields.collapse_button { return Ok(previous.clone()); }
            fields.nav_button_style
        };
        let context = self
            .group
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let button = unsafe {
            ImageView::new_image_button_with_style(
                context.clone(),
                &ConstructorResources::framework(),
                0,
                style,
            )?
        };
        let previous = self.fields.lock().unwrap_or_else(PoisonError::into_inner)
            .collapse_button.replace(button.clone());
        drop(previous);
        let view = button.inherited_view();
        let icon = self.fields.lock().unwrap_or_else(PoisonError::into_inner).collapse_icon.clone();
        unsafe { button.set_image_drawable_super(icon)?; }
        let description = self.fields.lock().unwrap_or_else(PoisonError::into_inner).collapse_description.clone();
        unsafe {
            view.set_content_description_sequence(description.map(|text| text.rooted()), None)?;
            view.set_layout_params(Some(self.expanded_child_params()))?;
            view.set_click_listener(Some(Arc::new(CollapseClick(self.same.clone()))))?;
        }
        Ok(button)
    }

    fn expanded_child_params(&self) -> Arc<ToolbarLayoutParams> {
        let flags = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .button_gravity
            & GRAVITY_VERTICAL_MASK;
        Arc::new(ToolbarLayoutParams::new(
            -2,
            -2,
            GRAVITY_START | flags,
            VIEW_TYPE_EXPANDED,
        ))
    }

    unsafe fn hide_children_for_expansion(&self) -> Result<()> {
        for index in (0..self.group.child_count()).rev() {
            let child = self.group.with_child_at_rooted(index, |_, source| {
                source.cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
            })?;
            if Self::child_view_type(child.view())? == VIEW_TYPE_EXPANDED
                || self.peek_menu_view().is_some_and(|menu| Arc::ptr_eq(child.view(), &menu.inherited_view())) {
                continue;
            }
            unsafe {
                self.group.remove_view_at(index as i32, None)?;
            }
            self.fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hidden_views
                .push(child.inward_binding());
        }
        Ok(())
    }

    unsafe fn restore_hidden_children(&self) -> Result<()> {
        let count = self.fields.lock().unwrap_or_else(PoisonError::into_inner).hidden_views.len();
        for index in (0..count).rev() {
            let hidden = self
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .hidden_views
                .get(index)
                .cloned()
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            let child = hidden.rooted()?;
            unsafe {
                self.group.add_view_default(Some(child.allocation()?))?;
            }
        }
        let retired = std::mem::take(&mut self.fields.lock().unwrap_or_else(PoisonError::into_inner).hidden_views);
        drop(retired);
        Ok(())
    }
}
