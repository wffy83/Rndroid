// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/IconMenuPresenter.java
//   Copyright (C) 2011 The Android Open Source Project

//! IconMenuPresenter. The original themed layout and item views remain the menu's only UI.
use super::{
    icon_item::IconMenuItemView,
    icon_view::IconMenuView,
    popup::{inflater, lock},
    r, show_menu_dialog, MenuBuilder, MenuItem, Presenter, PresenterCallback, Result,
};
use crate::{
    native_abs_saved_state::{SavedState, SavedStateLease},
    native_bundle_object::BundleReference,
    native_context_theme_wrapper::InflationThemeContext,
    native_dialog::DialogReference,
    native_layout_inflater::LayoutInflater,
    native_phone_window::PhoneWindow,
    native_sparse_array::SparseArray,
    native_text_view::TextView,
    native_view::{
        ConstructorResources, HierarchyState, OnClickListener, ViewBinding, ViewContext,
        ViewObject, ViewReference,
    },
    native_window::Window,
};
use native_throwable_sdk::{class_cast_message, null_pointer_failure};
use std::sync::{Arc, Mutex, Weak};

const VIEWS: &str = "android:menu:icon";
const OPEN_SUBMENU: &str = "android:menu:icon:submenu";
pub(crate) const PANEL_ID: i32 = r::ICON_MENU_PRESENTER as i32;

struct Fields {
    menu: Option<Arc<MenuBuilder>>,
    view: Option<ViewBinding>,
    more: Option<ViewBinding>,
    max_items: i32,
    submenu: Option<DialogReference>,
    submenu_id: i32,
}

pub(crate) struct IconMenuPresenter {
    same: Weak<Self>,
    window: Weak<Window>,
    callback: Arc<dyn PresenterCallback>,
    _theme: Arc<InflationThemeContext>,
    inflater: Arc<LayoutInflater>,
    fields: Mutex<Fields>,
}

impl IconMenuPresenter {
    pub(crate) unsafe fn for_panel(
        window: &Arc<Window>,
        context: Arc<dyn ViewContext>,
        callback: Arc<dyn PresenterCallback>,
    ) -> Result<Arc<Self>> {
        let theme = unsafe { InflationThemeContext::new(context.clone(), r::THEME_ICON_MENU)? };
        let inflater = unsafe {
            theme.layout_inflater_from(|| Ok(inflater(context.as_ref())?.inflater().clone()))?
        };
        Ok(Arc::new_cyclic(|same| Self {
            same: same.clone(),
            window: Arc::downgrade(window),
            callback,
            _theme: theme,
            inflater,
            fields: Mutex::new(Fields {
                menu: None,
                view: None,
                more: None,
                max_items: -1,
                submenu: None,
                submenu_id: 0,
            }),
        }))
    }

    pub(crate) unsafe fn menu_view(&self, parent: &ViewReference) -> Result<ViewReference> {
        let existing = lock(&self.fields).view.clone();
        if let Some(view) = existing {
            return view.rooted();
        }
        let view = unsafe {
            self.inflater.inflate(
                r::ICON_MENU_LAYOUT,
                Some(parent.clone()),
                false,
                &ConstructorResources::framework(),
            )?
        };
        let retired = lock(&self.fields).view.replace(view.inward_binding());
        drop(retired);
        let menu = self.menu()?;
        view.allocation()?
            .icon_menu_view()
            .ok_or_else(|| class_cast_message(None))?
            .initialize(menu);
        unsafe { self.update_views(&view)? };
        Ok(view)
    }

    fn menu(&self) -> Result<Arc<MenuBuilder>> {
        lock(&self.fields).menu.clone().ok_or_else(null_pointer_failure)
    }

    pub(crate) fn actual_item_count(&self) -> Result<i32> {
        let view = lock(&self.fields).view.clone().ok_or_else(null_pointer_failure)?;
        Ok(view.rooted()?
            .allocation()?
            .icon_menu_view()
            .ok_or_else(|| class_cast_message(None))?
            .num_actual_items())
    }

    fn item_fields(allocation: &dyn ViewObject) -> Result<(&TextView, &IconMenuItemView)> {
        let owner = allocation
            .text_view_superclass()
            .ok_or_else(|| class_cast_message(None))?
            .text_view_owner();
        let item = owner
            .parent_methods()
            .icon_menu_item()
            .ok_or_else(|| class_cast_message(None))?;
        Ok((owner, item))
    }

    unsafe fn add_item_view(
        icon: &IconMenuView,
        group: &ViewReference,
        child: &ViewReference,
        index: i32,
    ) -> Result<()> {
        let allocation = child.allocation()?;
        Self::item_fields(allocation.as_ref())?.1.attach_to(icon.weak_self());
        let background = unsafe { icon.item_background()? };
        unsafe { child.view().set_background_drawable(Some(background))? };
        if let Some(parent) = child
            .view()
            .parent()?
            .and_then(|parent| parent.inherited_group())
        {
            let source = parent.view().reference()?;
            unsafe { parent.remove_view(Some(allocation.clone()), Some(&source), Some(child))? };
        }
        unsafe {
            icon.group()
                .add_view_at_in_source(Some(allocation), index, Some(child), Some(group))
        }
    }

    unsafe fn create_more(&self, icon: &IconMenuView) -> Result<ViewReference> {
        let child = unsafe {
            self.inflater.inflate(
                r::ICON_MENU_ITEM_LAYOUT,
                None,
                false,
                &ConstructorResources::framework(),
            )?
        };
        let allocation = child.allocation()?;
        let (owner, item) = Self::item_fields(allocation.as_ref())?;
        let context = icon
            .group()
            .view()
            .context()
            .ok_or_else(null_pointer_failure)?;
        let resources = unsafe { context.view_resources()? }.ok_or_else(null_pointer_failure)?;
        let title = unsafe {
            crate::native_system_resources::resources_text(&resources, r::ICON_MENU_MORE_ITEM)?
        };
        unsafe { item.initialize(owner, Some(title.resident()), icon.more_icon())? };
        unsafe {
            child
                .view()
                .set_click_listener(Some(Arc::new(MoreClick(icon.weak_self()))))?
        };
        let retired = lock(&self.fields).more.replace(child.inward_binding());
        drop(retired);
        let background = unsafe { icon.item_background()? };
        unsafe { child.view().set_background_drawable(Some(background))? };
        Ok(child)
    }

    pub(crate) fn save_hierarchy(&self, bundle: &BundleReference) -> Result<()> {
        let hierarchy: HierarchyState = Arc::new(Mutex::new(SparseArray::new()));
        let view = lock(&self.fields).view.clone();
        if let Some(view) = view {
            unsafe {
                view.rooted()?
                    .allocation()?
                    .dispatch_save_instance_state(Some(&hierarchy))?
            };
        }
        bundle.put_sparse_saved_states(Some(VIEWS), Some(hierarchy))
    }

    pub(crate) fn restore_hierarchy(&self, bundle: &BundleReference) -> Result<()> {
        if let Some(hierarchy) =
            bundle.get_sparse_saved_states(VIEWS, PhoneWindow::saved_state_creator())?
        {
            let view = lock(&self.fields)
                .view
                .clone()
                .ok_or_else(null_pointer_failure)?;
            unsafe {
                view.rooted()?
                    .allocation()?
                    .dispatch_restore_instance_state(Some(&hierarchy))?
            };
        }
        let id = bundle.get_int(OPEN_SUBMENU, 0)?;
        if id > 0 {
            let menu = lock(&self.fields).menu.clone();
            if let Some(item) = menu.and_then(|menu| menu.find_item(id)) {
                self.submenu_selected(&item.submenu().ok_or_else(null_pointer_failure)?)?;
            }
        }
        Ok(())
    }

    unsafe fn update_views(&self, view: &ViewReference) -> Result<()> {
        let allocation = view.allocation()?;
        let icon = allocation
            .icon_menu_view()
            .ok_or_else(|| class_cast_message(None))?;
        let parent = icon.group();
        {
            let mut fields = lock(&self.fields);
            if fields.max_items < 0 {
                fields.max_items = icon.max_items();
            }
        }
        let overflow_menu = self.menu()?;
        let overflow_size = overflow_menu.with_overflow_items(|items| items.len() as i32)?;
        let needs_more = overflow_size > lock(&self.fields).max_items;
        self.menu()?.flag_action_items()?;
        let visible_menu = self.menu()?;
        let mut child_index = 0;
        let items = visible_menu.visible_item_count()?;
        for index in 0..items {
            let item = visible_menu.cached_visible_item(index)?;
            let size = self.menu()?.with_overflow_items(|items| items.len() as i32)?;
            let max_items = lock(&self.fields).max_items;
            let fits = (size == max_items && child_index < max_items)
                || child_index < max_items.wrapping_sub(1);
            if !fits || item.is_action_button() {
                continue;
            }
            let convert = parent
                .with_child_at_rooted(child_index as usize, |_, source| Ok(source.cloned()))?;
            let old = convert
                .as_ref()
                .map(ViewReference::allocation)
                .transpose()?;
            let previous = old
                .as_ref()
                .and_then(|allocation| Self::item_fields(allocation.as_ref()).ok());
            let old_item = previous.as_ref().and_then(|(_, row)| row.item());
            let row = match (&convert, previous) {
                (Some(convert), Some(_)) => convert.clone(),
                _ => unsafe {
                    self.inflater.inflate(
                        r::ICON_MENU_ITEM_LAYOUT,
                        Some(view.clone()),
                        false,
                        &ConstructorResources::framework(),
                    )?
                },
            };
            let row_allocation = row.allocation()?;
            let (owner, row_fields) = Self::item_fields(row_allocation.as_ref())?;
            unsafe { row_fields.bind(owner, item.clone())? };
            if old_item.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &item)) {
                unsafe {
                    row_allocation.set_pressed(false)?;
                    row_allocation.jump_drawables_to_current_state(None)?;
                }
            }
            if convert.as_ref().is_none_or(|old| !old.same_instance(&row)) {
                unsafe { Self::add_item_view(icon, view, &row, child_index)? };
            }
            child_index += 1;
        }
        while child_index < parent.child_count() as i32 {
            let more = lock(&self.fields).more.clone();
            let more = more.map(|more| more.rooted()).transpose()?;
            let is_more = parent.with_child_at(child_index as usize, |child| {
                Ok(match (child, more.as_ref()) {
                    (Some(child), Some(more)) => Arc::ptr_eq(&child.inherited_view(), more.view()),
                    _ => false,
                })
            })?;
            if is_more {
                child_index += 1;
            } else {
                unsafe { parent.remove_view_at(child_index, Some(view))? };
            }
        }
        let more = lock(&self.fields).more.clone();
        let more = more.map(|more| more.rooted()).transpose()?;
        if needs_more {
            let more = match more {
                Some(more) => more,
                None => unsafe { self.create_more(icon)? },
            };
            let attached = more
                .view()
                .parent()?
                .and_then(|parent| parent.inherited_group())
                .is_some_and(|owner| std::ptr::eq(owner.as_ref(), parent));
            if !attached {
                unsafe {
                    parent.add_view_at_in_source(Some(more.allocation()?), -1, Some(&more), Some(view))?
                };
            }
        } else if let Some(more) = more {
            unsafe { parent.remove_view(Some(more.allocation()?), Some(view), Some(&more))? };
        }
        icon.set_num_actual_items(if needs_more {
            lock(&self.fields).max_items.wrapping_sub(1)
        } else {
            // Use the list first obtained by this update. Reading the size
            // does not refresh it or call action item presenters again.
            overflow_menu.fields().overflow.len() as i32
        });
        Ok(())
    }
}

impl Presenter for IconMenuPresenter {
    fn init_for_menu(&self, _context: &Arc<dyn ViewContext>, menu: &MenuBuilder) -> Result<()> {
        let retired = {
            let mut fields = lock(&self.fields);
            fields.max_items = -1;
            fields.menu.replace(menu.self_arc()?)
        };
        drop(retired);
        Ok(())
    }

    fn update_menu_view(&self, _changed: bool) -> Result<()> {
        let view = lock(&self.fields).view.clone();
        if let Some(view) = view {
            unsafe { self.update_views(&view.rooted()?)? };
        }
        Ok(())
    }

    fn submenu_selected(&self, submenu: &Arc<MenuBuilder>) -> Result<bool> {
        if !submenu.has_visible_items()? {
            return Ok(false);
        }
        let window = self.window.upgrade().ok_or_else(null_pointer_failure)?;
        let events = Arc::new(SubmenuEvents(self.same.clone()));
        let dialog = unsafe { show_menu_dialog(submenu.clone(), &window, None, Some(events))? };
        let item = submenu.parent_item().ok_or_else(null_pointer_failure)?;
        let retired = {
            let mut fields = lock(&self.fields);
            fields.submenu_id = item.id();
            fields.submenu.replace(dialog)
        };
        drop(retired);
        self.callback.submenu_opened(Some(submenu))?;
        Ok(true)
    }

    fn close_menu(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        self.callback.menu_closed(menu, all)
    }
    fn flag_action_items(&self) -> Result<bool> {
        Ok(false)
    }
    fn expand_item(&self, _menu: &MenuBuilder, _item: &Arc<MenuItem>) -> Result<bool> {
        Ok(false)
    }
    fn collapse_item(&self, _menu: &MenuBuilder, _item: &Arc<MenuItem>) -> Result<bool> {
        Ok(false)
    }
    fn id(&self) -> i32 {
        PANEL_ID
    }

    fn save_instance_state(&self) -> Result<Option<SavedState>> {
        if lock(&self.fields).view.is_none() {
            return Ok(None);
        }
        let bundle = BundleReference::new();
        self.save_hierarchy(&bundle)?;
        let sub_id = lock(&self.fields).submenu_id;
        if sub_id > 0 {
            bundle.put_int(Some(OPEN_SUBMENU), sub_id)?;
        }
        Ok(Some(bundle.into_saved_state()))
    }

    fn restore_instance_state(&self, state: &SavedStateLease) -> Result<()> {
        let bundle = state
            .bundle_state()
            .ok_or_else(|| class_cast_message(None))?;
        self.restore_hierarchy(&bundle)
    }

    fn has_restore_target(&self) -> bool { lock(&self.fields).view.is_some() }
}

struct MoreClick(Weak<IconMenuView>);
impl OnClickListener for MoreClick {
    fn source_root(&self) -> Result<Option<native_application_abi::Reference>> {
        Ok(None)
    }
    unsafe fn on_click(&self, _source: &ViewReference) -> Result<()> {
        self.0
            .upgrade()
            .ok_or_else(null_pointer_failure)?
            .menu()?
            .on_mode_change()
    }
}

struct SubmenuEvents(Weak<IconMenuPresenter>);
impl PresenterCallback for SubmenuEvents {
    fn menu_closed(&self, _menu: &MenuBuilder, _all: bool) -> Result<()> {
        if let Some(owner) = self.0.upgrade() {
            let dialog = {
                let mut fields = lock(&owner.fields);
                fields.submenu_id = 0;
                fields.submenu.clone()
            };
            if let Some(dialog) = dialog {
                dialog.dismiss()?;
            }
            let retired = lock(&owner.fields).submenu.take();
            drop(retired);
        }
        Ok(())
    }

    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool> {
        if let (Some(owner), Some(item)) =
            (self.0.upgrade(), menu.and_then(MenuBuilder::parent_item))
        {
            lock(&owner.fields).submenu_id = item.id();
        }
        Ok(false)
    }
}
