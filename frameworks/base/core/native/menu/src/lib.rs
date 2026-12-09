// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/ContextMenuBuilder.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/view/menu/MenuBuilder.java
//   Copyright (C) 2006 The Android Open Source Project

//! Android's MenuBuilder, its items and presenter dispatch.
use crate::{
    native_spannable::TextRef,
    native_view::{ConstructorResources, DrawableReference, ViewBinding, ViewContext},
    native_view_configuration::ViewConfiguration,
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

pub(crate) mod adapter;
pub(crate) mod inflater;
mod item;
mod item_object;
mod dialog;
pub(crate) mod icon_item;
pub(crate) mod icon_presenter;
pub(crate) mod icon_saved_state;
pub(crate) mod icon_view;
pub(crate) mod list_presenter;
pub(crate) use dialog::show_menu_dialog;
pub(crate) use item::MenuItem;
mod popup;
mod popup_helper;
pub(crate) use popup::{should_preserve_icon_spacing, PresenterCallback};
pub(crate) use popup_helper::MenuPopupHelper;
mod popup_menu;
mod provider;
pub(crate) use provider::VisibilityListener;
mod sdk;
mod sdk_abi;
pub(crate) use sdk::{bind_action_menu_click, export_bound_inflater, export_inflater, export_item,
    export_menu, item_from_reference, menu_arc_from_reference, menu_from_reference};
pub(crate) use sdk_abi::{MenuDeclaration, MenuItemClick};
pub(crate) use popup_menu::PopupMenu;
mod cascading_popup;
mod standard_popup;
pub(crate) mod row;
mod saved_state;
mod shortcut;
pub(crate) use shortcut::key_character_map;
mod r {
    include!(concat!(env!("OUT_DIR"), "/menu_resource_ids.rs"));
}

type Result<T> = std::result::Result<T, CallbackFailure>;
const CATEGORY_ORDER: [u32; 6] = [1, 4, 5, 3, 2, 0];
const FLAG_PERFORM_NO_CLOSE: i32 = 1;

pub(crate) trait Callback: Send + Sync {
    fn action_mode(&self) -> Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>> { None }
    fn item_selected(&self, menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool>;
    fn mode_changed(&self, menu: &MenuBuilder) -> Result<()>;
}

pub(crate) trait Presenter: Send + Sync {
    fn init_for_menu(&self, context: &Arc<dyn ViewContext>, menu: &MenuBuilder) -> Result<()>;
    fn update_menu_view(&self, structure_changed: bool) -> Result<()>;
    fn submenu_selected(&self, submenu: &Arc<MenuBuilder>) -> Result<bool>;
    fn close_menu(&self, menu: &MenuBuilder, all: bool) -> Result<()>;
    fn flag_action_items(&self) -> Result<bool>;
    fn expand_item(&self, menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool>;
    fn collapse_item(&self, menu: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool>;
    fn id(&self) -> i32;
    fn save_instance_state(&self) -> Result<Option<crate::native_abs_saved_state::SavedState>>;
    fn has_restore_target(&self) -> bool { true }
    fn restore_instance_state(
        &self,
        state: &crate::native_abs_saved_state::SavedStateLease,
    ) -> Result<()>;
}

#[derive(Default)]
struct Header {
    title: Option<TextRef>,
    icon: Option<DrawableReference>,
    view: Option<ViewBinding>,
}

#[derive(Default)]
struct Fields {
    callback: Option<Arc<dyn Callback>>,
    /// Current View's context info / strong / copied to inserted items / next View or completion.
    context_menu_info: Option<Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>>,
    items: Vec<Arc<MenuItem>>,
    visible: Vec<Arc<MenuItem>>,
    action: Vec<Arc<MenuItem>>,
    overflow: Vec<Arc<MenuItem>>,
    visible_stale: bool,
    action_stale: bool,
    presenters: Option<Arc<Vec<Weak<dyn Presenter>>>>,
    expanded: Option<Arc<MenuItem>>,
    header: Header,
    default_show: u32,
    qwerty: bool,
    shortcuts: bool,
    optional_icons: bool,
    group_divider: bool,
    prevent_updates: bool,
    deferred_update: bool,
    closing: bool,
}

/// The originals own their items. An item's menu backedge and a submenu's parent
/// are accepted independently by outward menu/item handles and active presenters.
pub(crate) struct MenuBuilder {
    owner: std::thread::ThreadId,
    same: Weak<Self>,
    context_menu: bool,
    context: Arc<dyn ViewContext>,
    resources: Resources,
    parent: Option<(Weak<Self>, Weak<MenuItem>)>,
    fields: Mutex<Fields>,
}

impl MenuBuilder {
    /// # Safety
    /// The same Context's UI owner is active through resource and ViewConfiguration reads.
    pub(crate) unsafe fn new(context: Arc<dyn ViewContext>) -> Result<Arc<Self>> {
        unsafe { Self::with_parent(context, None, false) }
    }

    pub(crate) unsafe fn new_context_menu(context: Arc<dyn ViewContext>) -> Result<Arc<Self>> {
        unsafe { Self::with_parent(context, None, true) }
    }

    pub(super) fn is_context_menu(&self) -> bool { self.context_menu }

    unsafe fn with_parent(
        context: Arc<dyn ViewContext>,
        parent: Option<(Weak<Self>, Weak<MenuItem>)>,
        context_menu: bool,
    ) -> Result<Arc<Self>> {
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let menu = Arc::new_cyclic(|same| Self {
            same: same.clone(),
            owner: std::thread::current().id(),
            context,
            context_menu,
            resources,
            parent,
            fields: Mutex::new(Fields {
                visible_stale: true,
                action_stale: true,
                ..Fields::default()
            }),
        });
        unsafe { menu.set_shortcuts_visible_inner(true)? };
        Ok(menu)
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn self_arc(&self) -> Result<Arc<Self>> {
        self.same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn check_owner(&self) -> Result<()> {
        if self.owner == std::thread::current().id() {
            Ok(())
        } else {
            Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))
        }
    }

    pub(crate) fn context(&self) -> &Arc<dyn ViewContext> {
        &self.context
    }

    pub(crate) fn own_reference(&self) -> Result<Arc<Self>> {
        self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    unsafe fn context_drawable(&self, resource: u32) -> Result<Option<DrawableReference>> {
        let resources = unsafe { self.context.view_resources()? };
        let theme = unsafe { self.context.view_theme()? };
        let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe {
            crate::native_system_resources::reference_drawable_for_density(
                resources.borrowed_handle(),
                resource,
                0,
                theme.as_ref().map_or(
                    std::ptr::null(),
                    native_system_resources_client::Theme::borrowed_handle,
                ),
            )
        }
        .map(|drawable| drawable.map(|drawable| Arc::new(Mutex::new(drawable))))
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }

    pub(crate) fn root(&self) -> Result<Arc<Self>> {
        if let Some(parent) = self.parent_menu() {
            parent.root()
        } else {
            self.self_arc()
        }
    }

    pub(crate) fn parent_menu(&self) -> Option<Arc<Self>> {
        self.parent
            .as_ref()
            .and_then(|(parent, _)| parent.upgrade())
    }

    pub(crate) fn parent_item(&self) -> Option<Arc<MenuItem>> {
        self.parent.as_ref().and_then(|(_, item)| item.upgrade())
    }

    pub(crate) fn set_callback(&self, callback: Option<Arc<dyn Callback>>) {
        if let Some(parent) = self.parent_menu() {
            parent.set_callback(callback);
            return;
        }
        let retired = std::mem::replace(&mut self.fields().callback, callback);
        drop(retired);
    }

    pub(crate) fn on_mode_change(&self) -> Result<()> {
        let callback = self.fields().callback.clone();
        if let Some(callback) = callback {
            callback.mode_changed(self)?;
        }
        Ok(())
    }

    fn action_mode(&self) -> Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>> {
        let callback = self.fields().callback.clone();
        callback.and_then(|callback| callback.action_mode())
    }

    fn dispatch_selected(&self, origin: &Self, item: &Arc<MenuItem>) -> Result<bool> {
        let callback = self.fields().callback.clone();
        if let Some(callback) = callback {
            if callback.item_selected(origin, item)? {
                return Ok(true);
            }
        }
        self.parent_menu()
            .map_or(Ok(false), |parent| parent.dispatch_selected(origin, item))
    }

    pub(crate) fn set_default_show_as_action(&self, flags: u32) {
        self.fields().default_show = flags;
    }

    pub(crate) fn set_context_menu_info(
        &self, info: Option<Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>>,
    ) {
        let retired = std::mem::replace(&mut self.fields().context_menu_info, info);
        drop(retired);
    }

    pub(crate) fn add(
        &self,
        group: i32,
        id: i32,
        order: i32,
        title: Option<TextRef>,
    ) -> Result<Arc<MenuItem>> {
        let category = (order as u32) >> 16;
        let category = CATEGORY_ORDER.get(category as usize).ok_or_else(|| {
            native_throwable_sdk::illegal_argument_message(Some(
                crate::native_view::declaration_name!("order does not contain a valid category."),
            ))
        })?;
        let ordering = (category << 16) | (order as u32 & 0xffff);
        let item = {
            let mut fields = self.fields();
            let item = MenuItem::new(
                self.same.clone(),
                group,
                id,
                order,
                ordering,
                title,
                fields.default_show,
                fields.context_menu_info.clone(),
            );
            let index = fields
                .items
                .partition_point(|candidate| candidate.ordering() <= ordering);
            fields.items.insert(index, item.clone());
            item
        };
        self.items_changed(true)?;
        Ok(item)
    }

    unsafe fn add_intent_options(&self, group: i32, id: i32, order: i32, caller: Option<&native_application_abi::Reference>,
        specifics: Option<&[Option<&native_application_abi::Reference>]>, base: Option<&native_application_abi::Reference>,
        flags: i32, mut receive: impl FnMut(i32, Arc<MenuItem>) -> Result<()>) -> Result<i32> {
        const FLAG_APPEND_TO_GROUP: i32 = 1;
        let pm = self.context.application_package_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let options = pm.query_menu_activity_options(caller, specifics, base)?;
        if flags & FLAG_APPEND_TO_GROUP == 0 { self.remove_group(group)?; }
        let count = options.len() as i32;
        for option in options {
            let index = option.specific_index;
            let selected = if index < 0 { base } else {
                specifics.and_then(|intents| intents.get(index as usize)).copied().flatten()
            }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let intent = crate::native_intent_sdk_owner::copy_original(selected)?;
            let original = crate::native_intent_sdk_owner::original(&intent)?;
            original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.component = Some(option.component());
            let item = self.add(group, id, order, pm.menu_activity_label(&option)?)?;
            item.set_icon(pm.menu_activity_icon(&option)?, 0)?;
            item.set_intent(Some(native_application_abi::SharedReference::from_owned(intent)));
            if index >= 0 { receive(index, item)?; }
        }
        Ok(count)
    }

    /// # Safety
    /// The existing Context, theme and menu hierarchy remain on the original owner.
    pub(crate) unsafe fn add_submenu(
        &self,
        group: i32,
        id: i32,
        order: i32,
        title: Option<TextRef>,
    ) -> Result<Arc<Self>> {
        let item = self.add(group, id, order, title)?;
        unsafe { self.attach_submenu(&item) }
    }

    unsafe fn attach_submenu(&self, item: &Arc<MenuItem>) -> Result<Arc<Self>> {
        let submenu = unsafe {
            Self::with_parent(
                self.context.clone(),
                Some((self.same.clone(), Arc::downgrade(item))),
                false,
            )?
        };
        item.set_submenu(submenu.clone())?;
        Ok(submenu)
    }

    pub(crate) fn size(&self) -> usize {
        self.fields().items.len()
    }

    pub(crate) fn item(&self, index: i32) -> Result<Arc<MenuItem>> {
        let item = Self::indexed_item(&self.fields().items, index);
        item.map_err(Self::index_failure)
    }

    fn indexed_item(items: &[Arc<MenuItem>], index: i32) -> std::result::Result<Arc<MenuItem>, (i32, usize)> {
        items.get(index as usize).cloned().ok_or((index, items.len()))
    }

    fn index_failure((index, count): (i32, usize)) -> CallbackFailure {
        native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {index} out of bounds for length {count}").to_utf16_vec(),
        ))
    }

    pub(crate) fn find_item(&self, id: i32) -> Option<Arc<MenuItem>> {
        // Item IDs and child-menu links are reads. Traversal follows only the
        // strong downward links and does not call a provider or presenter.
        for item in &self.fields().items {
            if item.id() == id {
                return Some(item.clone());
            }
            if let Some(found) = item.submenu().and_then(|submenu| submenu.find_item(id)) {
                return Some(found);
            }
        }
        None
    }

    pub(crate) fn contains_direct_item(&self, item: &Arc<MenuItem>) -> bool {
        self.fields().items.iter().any(|entry| Arc::ptr_eq(entry, item))
    }

    pub(crate) fn find_item_index(&self, id: i32) -> Option<usize> {
        self.fields().items.iter().position(|item| item.id() == id)
    }

    pub(crate) fn find_group_index(&self, group: i32, from: i32) -> Option<usize> {
        let from = from.max(0) as usize;
        self.fields()
            .items
            .iter()
            .enumerate()
            .skip(from)
            .find_map(|(index, item)| (item.group() == group).then_some(index))
    }

    pub(crate) fn remove_item(&self, id: i32) -> Result<()> {
        if let Some(index) = self.find_item_index(id) {
            self.remove_item_at(index)?;
        }
        Ok(())
    }

    pub(crate) fn remove_item_at(&self, index: usize) -> Result<()> {
        let retired = {
            let mut fields = self.fields();
            (index < fields.items.len()).then(|| fields.items.remove(index))
        };
        if retired.is_some() {
            drop(retired);
            self.items_changed(true)?;
        }
        Ok(())
    }

    pub(crate) fn remove_group(&self, group: i32) -> Result<()> {
        let retired = {
            let mut fields = self.fields();
            let Some(start) = fields.items.iter().position(|item| item.group() == group) else {
                return Ok(());
            };
            let count = fields.items[start..]
                .iter()
                .take_while(|item| item.group() == group)
                .count();
            fields.items.drain(start..start + count).collect::<Vec<_>>()
        };
        drop(retired);
        self.items_changed(true)
    }

    pub(crate) fn clear(&self) -> Result<()> {
        if let Some(expanded) = self.expanded_item() {
            self.collapse(&expanded)?;
        }
        let retired = std::mem::take(&mut self.fields().items);
        drop(retired);
        self.items_changed(true)
    }

    fn exclusive_item_checked(&self, checked: &MenuItem) -> Result<()> {
        for index in 0..self.size() {
            let item = self.item(index as i32)?;
            if item.group() == checked.group() && item.is_checkable() && item.is_exclusive() {
                item.set_checked_int(std::ptr::eq(checked, item.as_ref()))?;
            }
        }
        Ok(())
    }

    pub(crate) fn set_group_checkable(
        &self,
        group: i32,
        checkable: bool,
        exclusive: bool,
    ) -> Result<()> {
        for index in 0..self.size() {
            let item = self.item(index as i32)?;
            if item.group() == group {
                item.set_exclusive(exclusive);
                item.set_checkable(checkable)?;
            }
        }
        Ok(())
    }

    pub(crate) fn set_group_visible(&self, group: i32, visible: bool) -> Result<()> {
        let mut changed = false;
        for item in self.fields().items.iter().filter(|item| item.group() == group) {
            changed |= item.set_visible_int(visible);
        }
        if changed {
            self.items_changed(true)?;
        }
        Ok(())
    }

    pub(crate) fn set_group_enabled(&self, group: i32, enabled: bool) -> Result<()> {
        for index in 0..self.size() {
            let item = self.item(index as i32)?;
            if item.group() == group {
                item.set_enabled(enabled)?;
            }
        }
        Ok(())
    }

    pub(crate) fn set_group_divider_enabled(&self, enabled: bool) {
        if let Some(parent) = self.parent_menu() {
            parent.set_group_divider_enabled(enabled);
        } else {
            self.fields().group_divider = enabled;
        }
    }

    pub(crate) fn group_divider_enabled(&self) -> bool {
        self.parent_menu().map_or_else(
            || self.fields().group_divider,
            |parent| parent.group_divider_enabled(),
        )
    }

    pub(crate) fn set_optional_icons_visible(&self, visible: bool) {
        self.fields().optional_icons = visible;
    }
    pub(crate) fn optional_icons_visible(&self) -> bool {
        self.fields().optional_icons
    }

    pub(crate) fn set_qwerty_mode(&self, enabled: bool) -> Result<()> {
        if let Some(parent) = self.parent_menu() {
            return parent.set_qwerty_mode(enabled);
        }
        self.fields().qwerty = enabled;
        self.items_changed(false)
    }

    pub(crate) fn is_qwerty(&self) -> bool {
        self.parent_menu()
            .map_or_else(|| self.fields().qwerty, |parent| parent.is_qwerty())
    }

    unsafe fn set_shortcuts_visible_inner(&self, requested: bool) -> Result<()> {
        let configuration = crate::native_system_resources::reference_configuration(
            self.resources.borrowed_handle(),
        )
        .map_err(|failure| failure.into_callback_failure())?;
        let visible = if requested && configuration.keyboard != 1 {
            unsafe {
                ViewConfiguration::get(
                    self.context.as_ref(),
                    &ConstructorResources::framework().configuration,
                )?
            }
            .should_show_menu_shortcuts_when_keyboard_present()
        } else {
            false
        };
        self.fields().shortcuts = visible;
        Ok(())
    }

    pub(crate) unsafe fn set_shortcuts_visible(&self, visible: bool) -> Result<()> {
        if let Some(parent) = self.parent_menu() {
            return unsafe { parent.set_shortcuts_visible(visible) };
        }
        if self.fields().shortcuts != visible {
            unsafe { self.set_shortcuts_visible_inner(visible)? };
            self.items_changed(false)?;
        }
        Ok(())
    }

    pub(crate) fn shortcuts_visible(&self) -> bool {
        self.parent_menu().map_or_else(
            || self.fields().shortcuts,
            |parent| parent.shortcuts_visible(),
        )
    }

    pub(crate) fn set_header_title(&self, title: Option<TextRef>) -> Result<()> {
        let (title, view) = {
            let mut fields = self.fields();
            let old = title.and_then(|title| fields.header.title.replace(title));
            (old, fields.header.view.take())
        };
        drop((title, view));
        self.items_changed(false)
    }

    pub(crate) fn header_title(&self) -> Option<TextRef> {
        self.fields().header.title.clone()
    }

    pub(crate) fn clear_header(&self) -> Result<()> {
        let retired = std::mem::take(&mut self.fields().header);
        drop(retired);
        self.items_changed(false)
    }

    pub(crate) fn clear_all(&self) -> Result<()> {
        self.fields().prevent_updates = true;
        self.clear()?;
        self.clear_header()?;
        {
            let mut fields = self.fields();
            fields.presenters = None;
            fields.prevent_updates = false;
            fields.deferred_update = false;
        }
        self.items_changed(true)
    }

    pub(crate) fn set_header_icon(&self, icon: Option<DrawableReference>) -> Result<()> {
        let (icon, view) = {
            let mut fields = self.fields();
            let old = icon.and_then(|icon| fields.header.icon.replace(icon));
            (old, fields.header.view.take())
        };
        drop((icon, view));
        self.items_changed(false)
    }

    pub(crate) fn set_header_view(&self, view: Option<ViewBinding>) -> Result<()> {
        let retired = {
            let mut fields = self.fields();
            if let Some(view) = view {
                std::mem::replace(&mut fields.header, Header { view: Some(view), ..Header::default() })
            } else {
                Header { view: fields.header.view.take(), ..Header::default() }
            }
        };
        drop(retired);
        self.items_changed(false)
    }

    pub(crate) fn header_icon(&self) -> Option<DrawableReference> {
        self.fields().header.icon.clone()
    }
    pub(crate) fn header_view(&self) -> Option<ViewBinding> {
        self.fields().header.view.clone()
    }

    pub(crate) fn add_presenter(
        &self,
        presenter: &Arc<dyn Presenter>,
        context: &Arc<dyn ViewContext>,
    ) -> Result<()> {
        {
            let mut fields = self.fields();
            let registrations = fields.presenters.get_or_insert_with(Arc::default);
            Arc::make_mut(registrations).push(Arc::downgrade(presenter));
        }
        presenter.init_for_menu(context, self)?;
        self.fields().action_stale = true;
        Ok(())
    }

    pub(crate) fn remove_presenter(&self, presenter: &Arc<dyn Presenter>) {
        let target = Arc::downgrade(presenter);
        self.retain_presenters(|member| member.strong_count() != 0 && !member.ptr_eq(&target));
    }

    fn retain_presenters(&self, keep: impl Fn(&Weak<dyn Presenter>) -> bool) {
        let mut fields = self.fields();
        let Some(registrations) = &mut fields.presenters else { return; };
        if registrations.iter().all(&keep) {
            return;
        }
        Arc::make_mut(registrations).retain(keep);
        if registrations.is_empty() {
            fields.presenters = None;
        }
    }

    /// Retain the registration order of this dispatch across reentrant changes.
    /// Upgrade just the next live presenter and hold no menu lock during callbacks.
    fn registered_presenters(&self) -> impl Iterator<Item = Arc<dyn Presenter>> + '_ {
        let registrations = self.fields().presenters.clone();
        let mut index = 0;
        std::iter::from_fn(move || {
            let registrations = registrations.as_ref()?;
            for registration in &registrations[index..] {
                index += 1;
                if let Some(presenter) = registration.upgrade() {
                    return Some(presenter);
                }
                self.retain_presenters(|candidate| !candidate.ptr_eq(registration));
            }
            None
        })
    }

    pub(crate) fn stop_dispatching(&self) -> bool {
        !std::mem::replace(&mut self.fields().prevent_updates, true)
    }

    pub(crate) fn start_dispatching(&self) -> Result<()> {
        let deferred = {
            let mut fields = self.fields();
            fields.prevent_updates = false;
            std::mem::take(&mut fields.deferred_update)
        };
        if deferred {
            self.items_changed(true)?;
        }
        Ok(())
    }

    pub(crate) fn items_changed(&self, structural: bool) -> Result<()> {
        let structural = {
            let mut fields = self.fields();
            if fields.prevent_updates {
                fields.deferred_update = true;
                return Ok(());
            }
            let structural = std::mem::take(&mut fields.deferred_update) || structural;
            if structural {
                fields.visible_stale = true;
                fields.action_stale = true;
            }
            if fields.presenters.is_none() {
                return Ok(());
            }
            fields.prevent_updates = true;
            structural
        };
        let updated = self.registered_presenters()
            .try_for_each(|presenter| presenter.update_menu_view(structural));
        self.finish_presenter_update(updated, true)
    }

    fn finish_presenter_update<T>(&self, update: Result<T>, opened_dispatch: bool) -> Result<T> {
        match update {
            Ok(value) => {
                self.start_dispatching()?;
                Ok(value)
            }
            Err(failure) => {
                self.defer_after_dispatch_failure(opened_dispatch);
                Err(failure)
            }
        }
    }

    /// Keep the next update pending without invoking another presenter while
    /// the current operation is returning its original callback failure.
    pub(crate) fn defer_after_dispatch_failure(&self, resume: bool) {
        let mut fields = self.fields();
        if resume { fields.prevent_updates = false; }
        fields.deferred_update = true;
        fields.visible_stale = true;
        fields.action_stale = true;
    }

    fn item_visibility_changed(&self) -> Result<()> {
        self.fields().visible_stale = true;
        self.items_changed(true)
    }

    fn action_request_changed(&self) -> Result<()> {
        self.fields().action_stale = true;
        self.items_changed(true)
    }

    pub(crate) fn has_visible_items(&self) -> Result<bool> {
        for index in 0..self.size() {
            if self.item(index as i32)?.is_visible()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn visible_item_count(&self) -> Result<usize> {
        self.refresh_visible_items()?;
        Ok(self.fields().visible.len())
    }

    /// Reads the current contents of the already acquired visible list, preserving
    /// any changes published by a nested callback since the caller read its length.
    pub(crate) fn cached_visible_item(&self, index: usize) -> Result<Arc<MenuItem>> {
        let item = Self::indexed_item(&self.fields().visible, index as i32);
        item.map_err(Self::index_failure)
    }

    fn refresh_visible_items(&self) -> Result<()> {
        let mut retired = {
            let mut fields = self.fields();
            if !fields.visible_stale {
                return Ok(());
            }
            std::mem::take(&mut fields.visible)
        };
        retired.clear();
        {
            let mut fields = self.fields();
            if fields.visible.capacity() == 0 {
                fields.visible = retired;
            }
        }
        // ActionProvider visibility can reenter. Read each item from the live list
        // and publish each accepted entry to the same cache before the next callback.
        for index in 0..self.size() {
            let item = self.item(index as i32)?;
            if item.is_visible()? {
                self.fields().visible.push(item);
            }
        }
        let mut fields = self.fields();
        fields.visible_stale = false;
        fields.action_stale = true;
        Ok(())
    }

    pub(crate) fn flag_action_items(&self) -> Result<()> {
        self.refresh_visible_items()?;
        if !self.fields().action_stale {
            return Ok(());
        }
        let mut flagged = false;
        for presenter in self.registered_presenters() {
            flagged |= presenter.flag_action_items()?;
        }
        let (mut old_action, mut old_overflow) = {
            let mut fields = self.fields();
            (std::mem::take(&mut fields.action), std::mem::take(&mut fields.overflow))
        };
        // Release old entries outside the lock and put the empty storage back
        // before the fallback reads visibility, which may call an ActionProvider.
        old_action.clear();
        old_overflow.clear();
        {
            let mut fields = self.fields();
            if fields.action.capacity() == 0 { fields.action = old_action; }
            if fields.overflow.capacity() == 0 { fields.overflow = old_overflow; }
        }
        if !flagged {
            self.refresh_visible_items()?;
        }
        let Fields { visible, action, overflow, action_stale, .. } = &mut *self.fields();
        if flagged {
            for item in visible {
                if item.is_action_button() {
                    action.push(item.clone());
                } else {
                    overflow.push(item.clone());
                }
            }
        } else {
            overflow.extend(visible.iter().cloned());
        }
        *action_stale = false;
        Ok(())
    }

    pub(crate) fn action_item_count(&self) -> Result<usize> {
        self.flag_action_items()?;
        Ok(self.fields().action.len())
    }

    pub(crate) fn cached_action_item(&self, index: usize) -> Result<Arc<MenuItem>> {
        let item = Self::indexed_item(&self.fields().action, index as i32);
        item.map_err(Self::index_failure)
    }

    pub(crate) fn with_overflow_items<T>(&self, read: impl FnOnce(&[Arc<MenuItem>]) -> T) -> Result<T> {
        self.with_popup_items(true, read)
    }

    // `read` inspects only menu data. Calls into presenters or APPs belong after it returns.
    fn with_popup_items<T>(&self, overflow_only: bool, read: impl FnOnce(&[Arc<MenuItem>]) -> T) -> Result<T> {
        if overflow_only {
            self.flag_action_items()?;
            Ok(read(&self.fields().overflow))
        } else {
            self.refresh_visible_items()?;
            Ok(read(&self.fields().visible))
        }
    }

    pub(crate) fn close(&self, all: bool) -> Result<()> {
        {
            let mut fields = self.fields();
            if fields.closing {
                return Ok(());
            }
            fields.closing = true;
        }
        let closed = self.registered_presenters().try_for_each(|presenter| presenter.close_menu(self, all));
        self.fields().closing = false;
        closed
    }

    fn dispatch_submenu(
        &self,
        submenu: &Arc<Self>,
        preferred: Option<&dyn Presenter>,
    ) -> Result<bool> {
        if self.fields().presenters.is_none() {
            return Ok(false);
        }
        let mut handled = preferred.map_or(Ok(false), |presenter| presenter.submenu_selected(submenu))?;
        // The preferred callback can replace the menu's presenter registrations.
        // Capture the fallback iteration after it returns, as CopyOnWriteArrayList does.
        for presenter in self.registered_presenters() {
            if !handled {
                handled = presenter.submenu_selected(submenu)?;
            }
        }
        Ok(handled)
    }

    /// # Safety
    /// Item callbacks, ActionProvider and derived presenters stay on this Context's owner.
    pub(crate) unsafe fn perform_item_action(
        &self,
        item: Option<Arc<MenuItem>>,
        preferred: Option<&dyn Presenter>,
        flags: i32,
    ) -> Result<bool> {
        let Some(item) = item.filter(|item| item.is_enabled()) else {
            return Ok(false);
        };
        let mut invoked = unsafe { item.invoke()? };
        let provider = item.action_provider();
        let provider_has_submenu = provider
            .as_ref()
            .map_or(Ok(false), |provider| provider.has_submenu())?;
        if item.has_collapsible_action_view()? {
            invoked |= item.expand_action_view()?;
            if invoked {
                self.close(true)?;
            }
        } else if item.has_submenu() || provider_has_submenu {
            let submenu = match item.submenu() {
                Some(submenu) => submenu,
                None => unsafe { self.attach_submenu(&item)? },
            };
            if let Some(provider) = provider.filter(|_| provider_has_submenu) {
                provider.prepare_submenu(&submenu)?;
            }
            invoked |= self.dispatch_submenu(&submenu, preferred)?;
            if !invoked {
                self.close(true)?;
            }
        } else if flags & FLAG_PERFORM_NO_CLOSE == 0 {
            self.close(true)?;
        }
        Ok(invoked)
    }

    pub(crate) fn expanded_item(&self) -> Option<Arc<MenuItem>> {
        self.fields().expanded.clone()
    }

    fn expand(&self, item: &Arc<MenuItem>) -> Result<bool> {
        if let Some(parent) = self.parent_menu() {
            return parent.expand(item);
        }
        self.change_expansion(item, true)
    }

    pub(crate) fn collapse(&self, item: &Arc<MenuItem>) -> Result<bool> {
        if let Some(parent) = self.parent_menu() {
            return parent.collapse(item);
        }
        if !self
            .expanded_item()
            .is_some_and(|expanded| Arc::ptr_eq(&expanded, item))
        {
            return Ok(false);
        }
        self.change_expansion(item, false)
    }

    fn change_expansion(&self, item: &Arc<MenuItem>, expand: bool) -> Result<bool> {
        if self.fields().presenters.is_none() {
            return Ok(false);
        }
        let opened_dispatch = self.stop_dispatching();
        let changed = (|| {
            for presenter in self.registered_presenters() {
                let handled = if expand { presenter.expand_item(self, item)? }
                    else { presenter.collapse_item(self, item)? };
                if handled { return Ok(true); }
            }
            Ok(false)
        })();
        let changed = self.finish_presenter_update(changed, opened_dispatch)?;
        if changed {
            let retired =
                std::mem::replace(&mut self.fields().expanded, expand.then(|| item.clone()));
            drop(retired);
        }
        Ok(changed)
    }
}
