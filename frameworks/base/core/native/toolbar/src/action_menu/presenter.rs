// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ActionMenuPresenter.java
//   Copyright (C) 2011 The Android Open Source Project

//! ActionMenuPresenter assigns cells and owns the live overflow and submenu windows.
use super::{lock, ActionMenuItemView, ActionMenuLayoutParams, ActionMenuView, Result};
use crate::{
    native_abs_saved_state::{SavedState, SavedStateLease},
    native_image_view::ImageView,
    native_layout_inflater::LayoutInflaterReference,
    native_menu::{
        icon_item::IconMenuItemView, row::ListMenuItemView,
        MenuBuilder, MenuItem, MenuPopupHelper, Presenter, PresenterCallback, VisibilityListener,
    },
    native_popup_window::{ActionItemPopup, ForwardingListener},
    native_text_view::TextView,
    native_view::{
        ConstructorResources, DrawableReference, ImageViewSuperclass, MeasureSpec,
        QueuedActionRoot, QueuedViewAction, ViewContext, ViewObject, ViewReference,
    },
};
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackToken;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, Weak},
};

mod saved_state;
pub(crate) use saved_state::create_from_parcel as create_presenter_state;

enum MenuRow<'a> {
    Action(&'a ActionMenuItemView),
    List(&'a ListMenuItemView),
    Icon(&'a TextView, &'a IconMenuItemView),
}

impl<'a> MenuRow<'a> {
    fn from_view(view: &'a dyn ViewObject) -> Option<Self> {
        if let Some(row) = view.action_menu_item_view() {
            return Some(Self::Action(row));
        }
        if let Some(row) = view.list_menu_item_view() {
            return Some(Self::List(row));
        }
        let text = view.text_view_superclass()?.text_view_owner();
        Some(Self::Icon(text, text.parent_methods().icon_menu_item()?))
    }

    fn item(&self) -> Option<Arc<MenuItem>> {
        match self {
            Self::Action(row) => row.item(),
            Self::List(row) => row.item(),
            Self::Icon(_, row) => row.item(),
        }
    }

    unsafe fn initialize(&self, item: &Arc<MenuItem>) -> Result<()> {
        match self {
            Self::Action(row) => unsafe { row.initialize(item) },
            Self::List(row) => unsafe { row.initialize(item.clone(), 0) },
            Self::Icon(text, row) => unsafe { row.initialize_item_view(text, item) },
        }
    }
}

struct Fields {
    menu: Weak<MenuBuilder>,
    popup_context: Option<Arc<dyn ViewContext>>,
    view: Weak<ActionMenuView>,
    callback: Option<Arc<dyn PresenterCallback>>,
    sub_ui_listener: Option<Arc<VisibilityListener>>,
    reserve_overflow: bool,
    reserve_overflow_set: bool,
    width: i32,
    cells: i32,
    strict: bool,
    width_limit: Option<i32>,
    item_limit: Option<i32>,
    max_items: i32,
    expanded_exclusive: bool,
    action_button_groups: HashSet<i32>,
    overflow_button: Option<Arc<ImageView>>,
    pending_icon: Option<Option<DrawableReference>>,
    pending_open: Option<Arc<OpenOverflow>>,
    overflow: Option<Arc<MenuPopupHelper>>,
    submenu: Option<Arc<MenuPopupHelper>>,
    popup_callback: Option<Arc<PopupCallback>>,
    open_submenu_id: i32,
    id: i32,
}

pub(crate) struct ActionMenuPresenter {
    same: Weak<Self>,
    context: Arc<dyn ViewContext>,
    fields: Mutex<Fields>,
}

impl ActionMenuPresenter {
    pub(crate) fn new(context: Arc<dyn ViewContext>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            same: same.clone(),
            fields: Mutex::new(Fields {
                menu: Weak::new(),
                popup_context: None,
                view: Weak::new(),
                callback: None,
                sub_ui_listener: None,
                reserve_overflow: false,
                reserve_overflow_set: false,
                width: 0,
                cells: 0,
                strict: false,
                width_limit: None,
                item_limit: None,
                max_items: 0,
                expanded_exclusive: false,
                action_button_groups: HashSet::new(),
                overflow_button: None,
                pending_icon: None,
                pending_open: None,
                overflow: None,
                submenu: None,
                popup_callback: None,
                open_submenu_id: 0,
                id: 0,
            }),
            context,
        })
    }

    /// Presenter created by the window decor's ToolbarWidgetWrapper.
    pub(crate) fn for_decor_toolbar(context: Arc<dyn ViewContext>) -> Arc<Self> {
        let presenter = Self::new(context);
        presenter.set_id(super::super::r::ACTION_MENU_PRESENTER as i32);
        presenter
    }

    pub(crate) fn set_callback(&self, callback: Option<Arc<dyn PresenterCallback>>) {
        let previous = std::mem::replace(&mut lock(&self.fields).callback, callback);
        drop(previous);
    }

    pub(crate) fn set_reserve_overflow(&self, reserve: bool) {
        let mut fields = lock(&self.fields);
        fields.reserve_overflow = reserve;
        fields.reserve_overflow_set = true;
    }

    pub(crate) fn set_width_limit(&self, width: i32, strict: bool) {
        let mut fields = lock(&self.fields);
        fields.width_limit = Some(width);
        fields.strict = strict;
    }

    pub(crate) fn set_item_limit(&self, count: i32) {
        let mut fields = lock(&self.fields);
        fields.item_limit = Some(count);
        fields.max_items = count;
    }

    pub(crate) fn set_id(&self, id: i32) {
        lock(&self.fields).id = id;
    }

    pub(crate) fn set_expanded_action_views_exclusive(&self, exclusive: bool) {
        lock(&self.fields).expanded_exclusive = exclusive;
    }

    pub(super) fn set_menu_view(&self, view: &ActionMenuView) {
        let menu = {
            let mut fields = lock(&self.fields);
            if fields.view.ptr_eq(&view.same) {
                return;
            }
            fields.view = view.same.clone();
            fields.menu.upgrade()
        };
        view.initialize(menu);
    }

    pub(crate) unsafe fn menu_view(&self, root: ViewReference) -> Result<Arc<ActionMenuView>> {
        let existing = lock(&self.fields).view.upgrade();
        if let Some(view) = existing {
            return Ok(view);
        }
        let inflater = unsafe { self.context.layout_inflater_reference()? };
        let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&inflater) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let child = unsafe {
            inflater.inflate(
                super::super::r::ACTION_MENU_LAYOUT,
                Some(root),
                false,
                &ConstructorResources::framework(),
            )?
        };
        let child = child.allocation()?;
        let view = child
            .action_menu_view()
            .and_then(|view| view.same.upgrade())
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        self.set_menu_view(&view);
        self.update_menu_view(true)?;
        let view = self.current_menu_view()?;
        view.set_presenter(self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        Ok(view)
    }

    fn menu_and_view(&self) -> (Option<Arc<MenuBuilder>>, Option<Arc<ActionMenuView>>) {
        let fields = lock(&self.fields);
        (fields.menu.upgrade(), fields.view.upgrade())
    }

    fn current_menu_view(&self) -> Result<Arc<ActionMenuView>> {
        lock(&self.fields).view.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn popup_context(&self) -> Result<Arc<dyn ViewContext>> {
        lock(&self.fields).popup_context.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn action_submenu(&self) -> Option<Arc<MenuPopupHelper>> {
        lock(&self.fields).submenu.clone()
    }

    unsafe fn overflow_button(&self) -> Result<Arc<ImageView>> {
        if let Some(button) = lock(&self.fields).overflow_button.clone() {
            return Ok(button);
        }
        let button = unsafe {
            ImageView::new_overflow_menu_button(
                self.context.clone(),
                &ConstructorResources::framework(),
                super::super::r::ACTION_OVERFLOW_BUTTON_STYLE,
                self.same.clone(),
            )?
        };
        let view = button.inherited_view();
        let source = view.reference()?;
        unsafe {
            view.set_clickable(true)?;
            view.set_focusable(1)?;
            view.set_visibility(0)?;
            source.with_read(|read| button.set_enabled_in_read(true, read))?;
        }
        let owner: Arc<dyn ActionItemPopup> = self
            .same
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let forwarder =
            unsafe { ForwardingListener::new_action_item(Arc::downgrade(&owner), &source)? };
        unsafe { view.set_touch_listener(Some(forwarder))? };
        let retired = lock(&self.fields).overflow_button.replace(button.clone());
        drop(retired);
        Ok(button)
    }

    pub(super) unsafe fn set_overflow_icon(&self, icon: Option<DrawableReference>) -> Result<()> {
        let button = lock(&self.fields).overflow_button.clone();
        if let Some(button) = button {
            return unsafe { button.set_image_drawable_super(icon) };
        }
        let retired = lock(&self.fields).pending_icon.replace(icon);
        drop(retired);
        Ok(())
    }

    pub(super) fn overflow_icon(&self) -> Option<DrawableReference> {
        let fields = lock(&self.fields);
        fields.overflow_button.as_ref().map_or_else(
            || fields.pending_icon.clone().flatten(),
            |button| button.image_drawable(),
        )
    }

    fn overflow_anchor(&self) -> Result<Option<ViewReference>> {
        let button = lock(&self.fields).overflow_button.clone();
        button
            .map(|button| button.inherited_view().reference())
            .transpose()
    }

    fn popup_callback(&self) -> Arc<dyn PresenterCallback> {
        lock(&self.fields)
            .popup_callback
            .get_or_insert_with(|| Arc::new(PopupCallback(self.same.clone())))
            .clone()
    }

    pub(crate) unsafe fn show_overflow_menu(&self) -> Result<bool> {
        let ready = {
            let fields = lock(&self.fields);
            fields.reserve_overflow && fields.pending_open.is_none()
        };
        if !ready || self.is_overflow_menu_showing() {
            return Ok(false);
        }
        let menu = {
            let fields = lock(&self.fields);
            if fields.view.strong_count() == 0 { return Ok(false); }
            fields.menu.upgrade()
        };
        let Some(menu) = menu else { return Ok(false); };
        let empty = menu.with_overflow_items(|items| items.is_empty())?;
        drop(menu);
        if empty {
            return Ok(false);
        }
        // Flagging action items can call a provider that reenters the
        // presenter. Use the actual menu and posting View after that work.
        let (menu, view) = self.menu_and_view();
        let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let anchor = self.overflow_anchor()?;
        let helper = MenuPopupHelper::new(
            self.popup_context()?,
            menu,
            anchor.as_ref(),
            true,
            [super::super::r::ACTION_OVERFLOW_MENU_STYLE, 0],
        );
        helper.set_gravity(0x0080_0005);
        helper.set_callback(Some(self.popup_callback()));
        let owner = self.same.clone();
        let popup = Arc::downgrade(&helper);
        helper.set_dismiss(Some(Arc::new(move |notify| {
            owner.upgrade().map_or(Ok(()), |owner| owner.overflow_dismissed(&popup, notify))
        })));
        let pending = Arc::new_cyclic(|same| OpenOverflow {
            same: same.clone(),
            presenter: self.same.clone(),
            helper,
            posting_view: Arc::downgrade(&view),
            token: CallbackToken::new(),
        });
        let token = pending.token;
        let previous = lock(&self.fields).pending_open.replace(pending.clone());
        let posted = (|| {
            if let Some(previous) = previous {
                self.cancel_pending_open(&previous)?;
            }
            unsafe { view.view().reference()?.post_queued_action(pending.clone(), 0) }
        })();
        match posted {
            Ok(true) => {}
            Ok(false) => self.clear_pending_open(token),
            Err(error) => {
                self.clear_pending_open(token);
                return Err(error);
            }
        }
        let callback = lock(&self.fields).callback.clone();
        if let Some(callback) = callback {
            if let Err(failure) = callback.submenu_opened(None) {
                // Retire only this callback's posted request and preserve its
                // failure even if queue cleanup also fails.
                let _ = self.cancel_pending_open(&pending);
                return Err(failure);
            }
        }
        Ok(true)
    }

    pub(super) unsafe fn hide_overflow_menu(&self) -> Result<bool> {
        let pending = lock(&self.fields).pending_open.clone();
        if let Some(pending) = pending {
            return self.cancel_pending_open(&pending).map(|()| true);
        }
        let showing = lock(&self.fields).overflow.clone();
        if let Some(showing) = showing {
            unsafe { showing.dismiss()? };
            return Ok(true);
        }
        Ok(false)
    }

    fn cancel_pending_open(&self, pending: &OpenOverflow) -> Result<()> {
        let canceled = pending.posting_view.upgrade().map_or(Ok(()), |view| {
            view.view().reference()?.remove_queued_action(pending).map(|_| ())
        });
        self.clear_pending_open(pending.token);
        canceled
    }

    fn clear_pending_open(&self, token: CallbackToken) {
        let retired = {
            let mut fields = lock(&self.fields);
            if fields.pending_open.as_ref().is_some_and(|pending| pending.token == token) {
                fields.pending_open.take()
            } else {
                None
            }
        };
        drop(retired);
    }

    unsafe fn hide_submenus(&self) -> Result<bool> {
        let showing = self.action_submenu();
        if let Some(showing) = showing {
            unsafe { showing.dismiss()? };
            return Ok(true);
        }
        Ok(false)
    }

    pub(in crate::native_toolbar) unsafe fn dismiss_popup_menus(&self) -> Result<bool> {
        let overflow = unsafe { self.hide_overflow_menu() };
        let submenu = unsafe { self.hide_submenus() };
        overflow.and_then(|overflow| submenu.map(|submenu| overflow | submenu))
    }

    pub(super) fn is_overflow_menu_showing(&self) -> bool {
        let popup = lock(&self.fields).overflow.clone();
        popup.is_some_and(|popup| popup.is_showing())
    }

    pub(super) fn is_overflow_menu_show_pending(&self) -> bool {
        let pending = lock(&self.fields).pending_open.is_some();
        pending || self.is_overflow_menu_showing()
    }

    unsafe fn item_view(
        &self,
        item: &Arc<MenuItem>,
        existing: Option<(&ViewReference, MenuRow<'_>)>,
        view: Option<&Arc<ActionMenuView>>,
    ) -> Result<ViewReference> {
        let custom = match item.action_view()? {
            Some(custom) if !item.has_collapsible_action_view()? => Some(custom),
            _ => None,
        };
        let child = if let Some(custom) = custom {
            custom.rooted()?
        } else if let Some((child, row)) = existing {
            unsafe { self.bind_row(row, item)? };
            child.clone()
        } else {
            let inflater = unsafe { self.context.layout_inflater_reference()? };
            let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&inflater) }
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let parent = view.map(|view| view.view().reference()).transpose()?;
            let child = unsafe {
                inflater.inflate(
                    super::super::r::ACTION_MENU_ITEM_LAYOUT,
                    parent,
                    false,
                    &ConstructorResources::framework(),
                )?
            };
            let allocation = child.allocation()?;
            let row = MenuRow::from_view(allocation.as_ref())
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { self.bind_row(row, item)? };
            child
        };
        unsafe {
            child
                .view()
                .set_visibility(if item.is_action_view_expanded() { 8 } else { 0 })?
        };
        let current = child.view().layout_params();
        view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !current.as_ref().and_then(|params| params.group_parameters())
            .is_some_and(|params| params.action_menu_layout().is_some()) {
            let generated = ActionMenuView::layout_params_from_existing(current.as_ref())?;
            child.view().set_layout_params(Some(generated))?;
        }
        Ok(child)
    }

    unsafe fn bind_row(&self, row: MenuRow<'_>, item: &Arc<MenuItem>) -> Result<()> {
        // The row's appearance callbacks run before the presenter casts it and binds its invoker.
        unsafe { row.initialize(item)? };
        let MenuRow::Action(row) = row else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        let invoker = lock(&self.fields).view.clone();
        row.set_presentation(invoker, self.same.clone());
        Ok(())
    }

    unsafe fn bind_action_rows(&self, menu: &MenuBuilder, view: &Arc<ActionMenuView>) -> Result<usize> {
        let group = view.group();
        menu.flag_action_items()?;
        // Flagging can run an action-view callback that installs a different menu.
        let menu = lock(&self.fields).menu.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let item_count = menu.visible_item_count()?;
        let mut child_index = 0;
        for index in 0..item_count {
            let item = menu.cached_visible_item(index)?;
            if !item.is_action_button() {
                continue;
            }
            let previous = if child_index < group.child_count() {
                Some(view.child(child_index)?)
            } else {
                None
            };
            let previous_allocation = previous
                .as_ref()
                .map(ViewReference::allocation)
                .transpose()?;
            let previous_row = previous_allocation
                .as_ref()
                .and_then(|child| MenuRow::from_view(child.as_ref()));
            let previous_item = previous_row.as_ref().and_then(MenuRow::item);
            let child = unsafe { self.item_view(&item, previous.as_ref().zip(previous_row), Some(view))? };
            let allocation = child.allocation()?;
            if previous_item.is_none_or(|previous| !Arc::ptr_eq(&previous, &item)) {
                unsafe { allocation.set_pressed(false)? };
                unsafe { allocation.jump_drawables_to_current_state(None)? };
            }
            if previous
                .as_ref()
                .is_none_or(|previous| !child.same_instance(previous))
            {
                if let Some(parent) = child.view().parent()? {
                    let parent = parent.inherited_group()
                        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                    unsafe { parent.remove_view(Some(allocation.clone()), None, Some(&child))? };
                }
                // BaseMenuPresenter reads mMenuView again after removing the old child.
                let current = self.current_menu_view()?;
                unsafe {
                    current.group().add_view_at_in_source(
                        Some(allocation), child_index as i32, Some(&child), None,
                    )?;
                }
            }
            child_index += 1;
        }
        Ok(child_index)
    }

    fn update_provider_listeners(&self, menu: &MenuBuilder) -> Result<()> {
        for index in 0..menu.action_item_count()? {
            let item = menu.cached_action_item(index)?;
            if let Some(provider) = item.action_provider() {
                let listener = lock(&self.fields)
                    .sub_ui_listener
                    .get_or_insert_with(|| {
                        let owner = self.same.clone();
                        Arc::new(move |visible| {
                            owner.upgrade().map_or(Ok(()), |owner| {
                                owner.on_sub_ui_visibility_changed(visible)
                            })
                        })
                    })
                    .clone();
                provider.set_sub_ui_visibility_listener(Some(listener));
            }
        }
        Ok(())
    }

    unsafe fn update_overflow_button(&self, visible: bool) -> Result<()> {
        if visible {
            let button = unsafe { self.overflow_button()? };
            let current = button
                .inherited_view()
                .parent()?
                .map(|parent| {
                    parent.inherited_group()
                        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
                })
                .transpose()?;
            let group = self.current_menu_view()?.group();
            if current
                .as_ref()
                .is_none_or(|parent| !Arc::ptr_eq(parent, &group))
            {
                if let Some(parent) = current {
                    unsafe { parent.remove_view(Some(button), None, None)? };
                }
                let group = self.current_menu_view()?.group();
                let button = lock(&self.fields).overflow_button.clone()
                    .map(|button| -> Arc<dyn ViewObject> { button });
                unsafe {
                    group.add_view(button, -1, ActionMenuLayoutParams::default(true)?)?
                };
            }
        } else {
            let button = lock(&self.fields).overflow_button.clone();
            if let Some(button) = button {
                let group = self.current_menu_view()?.group();
                let parent = button.inherited_view().parent()?.and_then(|parent| parent.inherited_group());
                if parent.is_some_and(|parent| Arc::ptr_eq(&parent, &group)) {
                    unsafe { group.remove_view(Some(button), None, None)? };
                }
            }
        }
        Ok(())
    }

    fn on_sub_ui_visibility_changed(&self, visible: bool) -> Result<()> {
        if visible {
            let callback = lock(&self.fields).callback.clone();
            if let Some(callback) = callback {
                callback.submenu_opened(None)?;
            }
        } else {
            let menu = lock(&self.fields).menu.upgrade();
            if let Some(menu) = menu {
                menu.close(false)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_toolbar) fn on_configuration_changed(&self) -> Result<()> {
        let uses_policy = lock(&self.fields).item_limit.is_none();
        if uses_policy {
            let max = unsafe { max_action_buttons(self.popup_context()?.as_ref())? };
            lock(&self.fields).max_items = max;
        }
        let menu = lock(&self.fields).menu.upgrade();
        if let Some(menu) = menu {
            menu.items_changed(true)?;
        }
        Ok(())
    }
    pub(in crate::native_toolbar) fn init_menu(&self, context: &Arc<dyn ViewContext>, menu: Option<&MenuBuilder>) -> Result<()> {
        use crate::native_system_resources::{density_for_resources, display_metrics_for_resources};
        use native_system_resources_client::ResourceReadError;
        let menu = menu.map(MenuBuilder::own_reference).transpose()?;
        let retired = {
            let mut fields = lock(&self.fields);
            fields.menu = menu.as_ref().map_or_else(Weak::new, Arc::downgrade);
            fields.popup_context.replace(context.clone())
        };
        drop(retired);
        let resources = unsafe { resources(context.as_ref())? };
        let width_limit = {
            let mut fields = lock(&self.fields);
            if !fields.reserve_overflow_set {
                // ActionBarPolicy.showsOverflowMenuButton() is always true on API 34.
                fields.reserve_overflow = true;
            }
            fields.width_limit
        };
        let width = match width_limit {
            Some(limit) => limit,
            None => {
                let metrics = display_metrics_for_resources(&resources)
                    .map_err(ResourceReadError::into_callback_failure)?;
                let width = metrics.fields().width_pixels / 2;
                width
            }
        };
        let uses_policy = lock(&self.fields).item_limit.is_none();
        if uses_policy {
            let max_items = max_buttons(&resources)?;
            lock(&self.fields).max_items = max_items;
        }
        let (reserve, existing_button) = {
            let fields = lock(&self.fields);
            (fields.reserve_overflow, fields.overflow_button.clone())
        };
        let width = if reserve {
            let button = if let Some(button) = existing_button {
                button
            } else {
                let button = unsafe { self.overflow_button()? };
                let icon = lock(&self.fields).pending_icon.clone();
                if let Some(icon) = icon {
                    unsafe { button.set_image_drawable_super(icon)? };
                    let retired = lock(&self.fields).pending_icon.take();
                    drop(retired);
                }
                let spec = MeasureSpec::make(0, MeasureSpec::UNSPECIFIED);
                unsafe { button.inherited_view().reference()?.measure(spec, spec)? };
                button
            };
            width.wrapping_sub(button.inherited_view().measured_width())
        } else {
            let retired = lock(&self.fields).overflow_button.take();
            drop(retired);
            width
        };
        lock(&self.fields).width = width;
        let density = density_for_resources(&resources)
            .map_err(ResourceReadError::into_callback_failure)?;
        let cells = (density * 56.0) as i32;
        lock(&self.fields).cells = cells;
        Ok(())
    }
}

impl Presenter for ActionMenuPresenter {
    fn init_for_menu(&self, context: &Arc<dyn ViewContext>, menu: &MenuBuilder) -> Result<()> {
        self.init_menu(context, Some(menu))
    }

    fn update_menu_view(&self, _structure_changed: bool) -> Result<()> {
        let view = self.current_menu_view()?;
        if view.view().parent()?.is_some_and(|parent| parent.inherited_group().is_none()) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let group = view.group();
        let menu = lock(&self.fields).menu.upgrade();
        let mut index = if let Some(menu) = menu {
            unsafe { self.bind_action_rows(&menu, &view)? }
        } else {
            0
        };
        while index < group.child_count() {
            let child = view.child(index)?;
            let overflow = lock(&self.fields).overflow_button.clone();
            if overflow.as_ref().is_some_and(|button| Arc::ptr_eq(&button.inherited_view(), child.view())) {
                index += 1;
            } else {
                unsafe { group.remove_view_at(index as i32, None)? };
            }
        }

        // BaseMenuPresenter works on the original parent. The following
        // ActionMenuPresenter steps read the current owners after View callbacks.
        self.current_menu_view()?.view().request_layout()?;
        let menu = lock(&self.fields).menu.upgrade();
        if let Some(menu) = menu { self.update_provider_listeners(&menu)?; }
        let menu = lock(&self.fields).menu.upgrade();
        let has_items = if let Some(menu) = menu {
            menu.with_overflow_items(|items| match items {
                [] => false,
                [only] => !only.is_action_view_expanded(),
                _ => true,
            })?
        } else {
            false
        };
        let reserve = lock(&self.fields).reserve_overflow;
        unsafe { self.update_overflow_button(reserve && has_items)? };
        let reserve = lock(&self.fields).reserve_overflow;
        self.current_menu_view()?.set_overflow_reserved(reserve);
        Ok(())
    }

    fn submenu_selected(&self, submenu: &Arc<MenuBuilder>) -> Result<bool> {
        if !submenu.has_visible_items()? {
            return Ok(false);
        }
        let (menu, view) = self.menu_and_view();
        let (Some(menu), Some(view)) = (menu, view) else {
            return Ok(false);
        };
        let mut top = submenu.clone();
        loop {
            let Some(parent) = top.parent_menu() else {
                return Ok(false);
            };
            if Arc::ptr_eq(&parent, &menu) {
                break;
            }
            top = parent;
        }
        let item = top
            .parent_item()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut anchor = None;
        let group = view.group();
        for index in 0..group.child_count() {
            anchor = group.with_child_at_rooted(index, |child, source| {
                let bound_item = child
                    .and_then(|child| MenuRow::from_view(child.as_ref()))
                    .and_then(|row| row.item());
                Ok(source
                    .filter(|_| bound_item.is_some_and(|bound| Arc::ptr_eq(&bound, &item)))
                    .cloned())
            })?;
            if anchor.is_some() {
                break;
            }
        }
        let Some(anchor) = anchor else {
            return Ok(false);
        };
        let sub_item = submenu
            .parent_item()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let opening_id = sub_item.id();
        let (previous_id, previous_popup) = {
            let mut fields = lock(&self.fields);
            let previous_id = std::mem::replace(&mut fields.open_submenu_id, opening_id);
            (previous_id, fields.submenu.as_ref().map(Arc::downgrade))
        };
        let prepared = (|| {
            let show_icon = unsafe { crate::native_menu::should_preserve_icon_spacing(submenu)? };
            let anchor = if sub_item.is_action_button() {
                anchor
            } else if let Some(button) = self.overflow_anchor()? {
                button
            } else {
                self.current_menu_view()?.view().reference()?
            };
            let helper = MenuPopupHelper::new(
                self.popup_context()?,
                submenu.clone(),
                Some(&anchor),
                false,
                [super::super::r::ACTION_OVERFLOW_MENU_STYLE, 0],
            );
            Ok::<_, native_handler_runtime::CallbackFailure>((helper, show_icon))
        })();
        let (helper, show_icon) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                let mut fields = lock(&self.fields);
                if fields.open_submenu_id == opening_id
                    && same_popup(fields.submenu.as_ref(), previous_popup.as_ref())
                {
                    fields.open_submenu_id = previous_id;
                }
                return Err(error);
            }
        };
        helper.set_force_show_icon(show_icon);
        helper.set_callback(Some(self.popup_callback()));
        let owner = self.same.clone();
        let popup = Arc::downgrade(&helper);
        let on_dismiss = popup.clone();
        helper.set_dismiss(Some(Arc::new(move |_| {
            if let Some(owner) = owner.upgrade() {
                owner.clear_submenu(&on_dismiss);
            }
            Ok(())
        })));
        let retired = lock(&self.fields).submenu.replace(helper.clone());
        drop(retired);
        let opened = (|| {
            unsafe { helper.show()? };
            if !same_popup(lock(&self.fields).submenu.as_ref(), Some(&popup)) {
                return Ok(false);
            }
            let callback = lock(&self.fields).callback.clone();
            if let Some(callback) = callback {
                callback.submenu_opened(Some(submenu))?;
            }
            Ok(true)
        })();
        if opened.is_err() {
            // Only close the failed popup. A menu callback can already have
            // installed a replacement while the actual window was opening.
            self.clear_submenu(&popup);
            helper.set_callback(None);
            let _ = unsafe { helper.dismiss() };
        } else if matches!(opened, Ok(false)) {
            helper.set_callback(None);
            unsafe { helper.dismiss()? };
        }
        opened
    }

    fn close_menu(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        unsafe { self.dismiss_popup_menus()? };
        let callback = lock(&self.fields).callback.clone();
        if let Some(callback) = callback {
            callback.menu_closed(menu, all)?;
        }
        Ok(())
    }

    fn flag_action_items(&self) -> Result<bool> {
        let menu = lock(&self.fields).menu.upgrade();
        let item_count = menu.as_ref().map(|menu| menu.visible_item_count()).transpose()?.unwrap_or(0);
        let (view, mut limit, mut width, reserve, exclusive) = {
            let fields = lock(&self.fields);
            (
                fields.view.upgrade(),
                fields.max_items,
                fields.width,
                fields.reserve_overflow,
                fields.expanded_exclusive,
            )
        };
        let mut required = 0i32;
        let mut requested = 0i32;
        let mut overflow = false;
        if let Some(menu) = &menu {
            for index in 0..item_count {
                let item = menu.cached_visible_item(index)?;
                if item.requires_action_button() {
                    required = required.wrapping_add(1);
                } else if item.requests_action_button() {
                    requested = requested.wrapping_add(1);
                } else {
                    overflow = true;
                }
                if exclusive && item.is_action_view_expanded() {
                    limit = 0;
                }
            }
        }
        if reserve && (overflow || required.wrapping_add(requested) > limit) {
            limit = limit.wrapping_sub(1);
        }
        limit = limit.wrapping_sub(required);
        let spec = MeasureSpec::make(0, MeasureSpec::UNSPECIFIED);
        let mut first_width = 0;
        let (mut cells, cell_size) = {
            let mut fields = lock(&self.fields);
            fields.action_button_groups.clear();
            if fields.strict {
                let cells = super::layout::cell_count(width, fields.cells)?;
                let remainder = super::layout::cell_count(width.wrapping_rem(fields.cells), cells)?;
                (cells, fields.cells.wrapping_add(remainder))
            } else {
                (0, 0)
            }
        };
        let Some(menu) = menu else { return Ok(true); };
        for index in 0..item_count {
            let item = menu.cached_visible_item(index)?;
            let group = item.group();
            let required = item.requires_action_button();
            let requested = item.requests_action_button();
            if !required && !requested {
                item.set_is_action_button(false);
                continue;
            }
            let (in_group, strict) = {
                let fields = lock(&self.fields);
                (fields.action_button_groups.contains(&group), fields.strict)
            };
            let mut is_action =
                required || (limit > 0 || in_group) && width > 0 && (!strict || cells > 0);
            if is_action {
                let child = unsafe { self.item_view(&item, None, view.as_ref())? };
                let measure_strict = lock(&self.fields).strict;
                if measure_strict {
                    let used = unsafe {
                        super::layout::measure_child_for_cells(&child, cell_size, cells, spec, 0)?
                    };
                    cells = cells.wrapping_sub(used);
                    if !required && used == 0 {
                        is_action = false;
                    }
                } else {
                    unsafe { child.measure(spec, spec)? };
                }
                let measured = child.view().measured_width();
                width = width.wrapping_sub(measured);
                if first_width == 0 {
                    first_width = measured;
                }
                if !required {
                    is_action &= if lock(&self.fields).strict {
                        width >= 0
                    } else {
                        width.wrapping_add(first_width) > 0
                    };
                }
            }
            if is_action && group != 0 {
                lock(&self.fields).action_button_groups.insert(group);
            } else if in_group {
                lock(&self.fields).action_button_groups.remove(&group);
                for prior_index in 0..index {
                    let prior = menu.cached_visible_item(prior_index)?;
                    if prior.group() == group {
                        if prior.is_action_button() {
                            limit = limit.wrapping_add(1);
                        }
                        prior.set_is_action_button(false);
                    }
                }
            }
            if !required && is_action {
                limit = limit.wrapping_sub(1);
            }
            item.set_is_action_button(is_action);
        }
        Ok(true)
    }

    // The expanded action view belongs to Toolbar's own ExpandedActionViewMenuPresenter.
    fn expand_item(&self, _menu: &MenuBuilder, _item: &Arc<MenuItem>) -> Result<bool> {
        Ok(false)
    }
    fn collapse_item(&self, _menu: &MenuBuilder, _item: &Arc<MenuItem>) -> Result<bool> {
        Ok(false)
    }
    fn id(&self) -> i32 {
        lock(&self.fields).id
    }

    fn save_instance_state(&self) -> Result<Option<SavedState>> {
        Ok(Some(saved_state::new(lock(&self.fields).open_submenu_id)))
    }

    fn has_restore_target(&self) -> bool {
        let view = lock(&self.fields).view.upgrade();
        view.is_some_and(|view| view.view().window_token().is_some())
    }

    fn restore_instance_state(&self, state: &SavedStateLease) -> Result<()> {
        let id = saved_state::id(state)?;
        if id > 0 {
            let menu = lock(&self.fields).menu.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(item) = menu.find_item(id) {
                let submenu = item
                    .submenu()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.submenu_selected(&submenu)?;
            }
        }
        Ok(())
    }
}

impl ActionMenuPresenter {
    fn overflow_dismissed(&self, popup: &Weak<MenuPopupHelper>, notify: bool) -> Result<()> {
        let (pending, menu) = {
            let mut fields = lock(&self.fields);
            // A window can close in a callback during tryShow, before the
            // queued open publishes it as the current overflow popup.
            let pending = fields.pending_open.take_if(|pending| same_popup(Some(&pending.helper), Some(popup)));
            let owned = pending.is_some() || same_popup(fields.overflow.as_ref(), Some(popup));
            let menu = if owned && notify { fields.menu.upgrade() } else { None };
            (pending, menu)
        };
        // Keep the original overflow member visible to the menu close callback.
        let closed = menu.map_or(Ok(()), |menu| menu.close(true));
        let retired = lock(&self.fields).overflow.take_if(|open| same_popup(Some(open), Some(popup)));
        drop((pending, retired));
        closed
    }

    fn clear_submenu(&self, matching: &Weak<MenuPopupHelper>) {
        let retired = {
            let mut fields = lock(&self.fields);
            if same_popup(fields.submenu.as_ref(), Some(matching)) {
                fields.open_submenu_id = 0;
                fields.submenu.take()
            } else {
                None
            }
        };
        drop(retired);
    }
}

fn same_popup(current: Option<&Arc<MenuPopupHelper>>, matching: Option<&Weak<MenuPopupHelper>>) -> bool {
    match (current, matching) {
        (Some(current), Some(matching)) => std::ptr::eq(Arc::as_ptr(current), matching.as_ptr()),
        (None, None) => true,
        _ => false,
    }
}

struct PopupCallback(Weak<ActionMenuPresenter>);
impl PresenterCallback for PopupCallback {
    fn menu_closed(&self, menu: &MenuBuilder, all: bool) -> Result<()> {
        if let Some(owner) = self.0.upgrade() {
            if menu.parent_menu().is_some() {
                menu.root()?.close(false)?;
            }
            let callback = lock(&owner.fields).callback.clone();
            if let Some(callback) = callback {
                callback.menu_closed(menu, all)?;
            }
        }
        Ok(())
    }

    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool> {
        let Some(menu) = menu else { return Ok(false); };
        let Some(owner) = self.0.upgrade() else {
            return Ok(false);
        };
        let item = menu.parent_item().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let callback = {
            let mut fields = lock(&owner.fields);
            fields.open_submenu_id = item.id();
            fields.callback.clone()
        };
        callback.map_or(Ok(false), |callback| callback.submenu_opened(Some(menu)))
    }
}

impl ActionItemPopup for ActionMenuPresenter {
    unsafe fn start(&self) -> Result<bool> {
        unsafe { self.show_overflow_menu()? };
        Ok(true)
    }
    unsafe fn stop(&self) -> Result<bool> {
        if lock(&self.fields).pending_open.is_some() {
            return Ok(false);
        }
        unsafe { self.hide_overflow_menu()? };
        Ok(true)
    }
    fn list(&self) -> Option<Arc<crate::native_adapter::list_view::ListView>> {
        let overflow = lock(&self.fields).overflow.clone();
        overflow.and_then(|overflow| overflow.list())
    }
}

struct OpenOverflow {
    same: Weak<Self>,
    presenter: Weak<ActionMenuPresenter>,
    helper: Arc<MenuPopupHelper>,
    posting_view: Weak<ActionMenuView>,
    token: CallbackToken,
}

impl QueuedViewAction for OpenOverflow {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        Ok(self
            .same
            .upgrade()
            .map(|action| {
                // OpenOverflowRunnable encloses its original presenter. The queue
                // owns that capture while the presenter tracks the pending action.
                let presenter = self.presenter.upgrade().map(|owner| SourceLease::Rust(owner));
                QueuedActionRoot::new(action, presenter)
            }))
    }

    unsafe fn run(&self) -> Result<()> {
        let Some(owner) = self.presenter.upgrade() else {
            return Ok(());
        };
        let menu = {
            let fields = lock(&owner.fields);
            if !fields.pending_open.as_ref().is_some_and(|pending| pending.token == self.token) {
                return Ok(());
            }
            fields.menu.upgrade()
        };
        let opened = (|| {
            if let Some(menu) = menu {
                menu.on_mode_change()?;
            }
            let (current, view) = {
                let fields = lock(&owner.fields);
                let current = fields.pending_open.as_ref().is_some_and(|pending| pending.token == self.token);
                (current, fields.view.upgrade())
            };
            if current && view.is_some_and(|view| view.view().window_token().is_some()) {
                unsafe { self.helper.try_show(None) }
            } else {
                Ok(false)
            }
        })();
        let opened = match opened {
            Ok(opened) => opened,
            Err(error) => {
                owner.clear_pending_open(self.token);
                return Err(error);
            }
        };
        let (matching, pending, previous) = {
            let mut fields = lock(&owner.fields);
            if fields.pending_open.as_ref().is_some_and(|pending| pending.token == self.token) {
                let pending = fields.pending_open.take();
                let previous = if opened {
                    fields.overflow.replace(self.helper.clone())
                } else {
                    None
                };
                (true, pending, previous)
            } else {
                (false, None, None)
            }
        };
        drop((pending, previous));
        if !matching && opened {
            unsafe { self.helper.dismiss()? };
        }
        Ok(())
    }
}

unsafe fn resources(
    context: &dyn ViewContext,
) -> Result<native_system_resources_client::Resources> {
    unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

unsafe fn max_action_buttons(context: &dyn ViewContext) -> Result<i32> {
    max_buttons(&unsafe { resources(context)? })
}

fn max_buttons(resources: &native_system_resources_client::Resources) -> Result<i32> {
    let config = crate::native_system_resources::configuration_for_resources(resources)?;
    Ok(config.with_fields(|config| {
        let width = config.screen_width_dp;
        let height = config.screen_height_dp;
        let smallest = config.smallest_screen_width_dp;
        if smallest > 600 || width > 960 && height > 720 || width > 720 && height > 960 {
            5
        } else if width >= 500 || width > 640 && height > 480 || width > 480 && height > 640 {
            4
        } else if width >= 360 {
            3
        } else {
            2
        }
    }))
}
