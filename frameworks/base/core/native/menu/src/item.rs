// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuItemImpl.java
//   Copyright (C) 2006 The Android Open Source Project

//! MenuItemImpl holds the original menu entry and its item-specific callbacks.
use super::provider::ActionProvider;
use super::{MenuBuilder, Result};
use crate::{
    native_key_event::KeyEvent,
    native_spannable::TextRef,
    native_view::{with_drawable, ConstructorResources, DrawableReference, ViewBinding},
    native_view_configuration::ViewConfiguration,
};
use native_application_abi::SharedReference;
use native_color_state_list_client::ColorStateList;
use std::sync::{atomic::AtomicI32, Arc, Mutex, MutexGuard, PoisonError, Weak};

const CHECKABLE: u32 = 1;
const CHECKED: u32 = 2;
const EXCLUSIVE: u32 = 4;
const HIDDEN: u32 = 8;
const ENABLED: u32 = 16;
const IS_ACTION: u32 = 32;
const IF_ROOM: u32 = 1;
const ALWAYS: u32 = 2;
const WITH_TEXT: u32 = 4;
const COLLAPSE_ACTION_VIEW: u32 = 8;
const META_CTRL_ON: i32 = 0x1000;

pub(crate) trait ActionExpandListener: Send + Sync {
    fn expand(&self, item: &Arc<MenuItem>) -> Result<bool>;
    fn collapse(&self, item: &Arc<MenuItem>) -> Result<bool>;
}

pub(crate) type ClickListener = dyn Fn(&Arc<MenuItem>) -> Result<bool> + Send + Sync;
pub(crate) type ItemCallback = dyn Fn() -> Result<()> + Send + Sync;

struct Fields {
    flags: u32,
    show: u32,
    title: Option<TextRef>,
    condensed: Option<TextRef>,
    content_description: Option<TextRef>,
    tooltip: Option<TextRef>,
    numeric: (u16, i32),
    alphabetic: (u16, i32),
    submenu: Option<Arc<MenuBuilder>>,
    click: Option<Arc<ClickListener>>,
    callback: Option<Arc<ItemCallback>>,
    intent: Option<SharedReference>,
    action_view: Option<ViewBinding>,
    provider: Option<Arc<ActionProvider>>,
    expand_listener: Option<Arc<dyn ActionExpandListener>>,
    expanded: bool,
    icon: Option<DrawableReference>,
    icon_res: u32,
    icon_tint: Option<Option<ColorStateList>>,
    icon_mode: Option<Option<i32>>,
    apply_icon_tint: bool,
}

pub(crate) struct MenuItem {
    menu: Weak<MenuBuilder>,
    group: i32,
    id: i32,
    order: i32,
    ordering: u32,
    /// Opening View's contextual row / shared / exposed by getMenuInfo / menu item release.
    context_menu_info: Option<Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>>,
    pub(super) identity_hash: AtomicI32,
    fields: Mutex<Fields>,
}

impl MenuItem {
    pub(super) fn new(
        menu: Weak<MenuBuilder>,
        group: i32,
        id: i32,
        order: i32,
        ordering: u32,
        title: Option<TextRef>,
        show: u32,
        context_menu_info: Option<Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            menu,
            group,
            id,
            order,
            ordering,
            context_menu_info,
            identity_hash: AtomicI32::new(0),
            fields: Mutex::new(Fields {
                flags: ENABLED,
                show,
                title,
                condensed: None,
                content_description: None,
                tooltip: None,
                numeric: (0, META_CTRL_ON),
                alphabetic: (0, META_CTRL_ON),
                submenu: None,
                click: None,
                callback: None,
                intent: None,
                action_view: None,
                provider: None,
                expand_listener: None,
                expanded: false,
                icon: None,
                icon_res: 0,
                icon_tint: None,
                icon_mode: None,
                apply_icon_tint: false,
            }),
        })
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn context_menu_info(&self) -> Option<&Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>> {
        self.context_menu_info.as_ref()
    }

    pub(super) fn menu(&self) -> Result<Arc<MenuBuilder>> {
        self.menu
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn group(&self) -> i32 {
        self.group
    }
    pub(crate) fn id(&self) -> i32 {
        self.id
    }
    pub(crate) fn order(&self) -> i32 {
        self.order
    }
    pub(crate) fn ordering(&self) -> u32 {
        self.ordering
    }

    fn set_flag(&self, bit: u32, enabled: bool) -> bool {
        let mut fields = self.fields();
        let before = fields.flags;
        fields.flags = (before & !bit) | if enabled { bit } else { 0 };
        before != fields.flags
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.fields().flags & ENABLED != 0
    }
    pub(crate) fn is_checkable(&self) -> bool {
        self.fields().flags & CHECKABLE != 0
    }
    pub(crate) fn is_checked(&self) -> bool {
        self.fields().flags & CHECKED != 0
    }
    pub(crate) fn is_exclusive(&self) -> bool {
        self.fields().flags & EXCLUSIVE != 0
    }
    pub(crate) fn is_action_button(&self) -> bool {
        self.fields().flags & IS_ACTION != 0
    }

    pub(crate) fn set_enabled(&self, enabled: bool) -> Result<()> {
        self.set_flag(ENABLED, enabled);
        self.menu()?.items_changed(false)
    }

    pub(crate) fn set_checkable(&self, checkable: bool) -> Result<()> {
        if self.set_flag(CHECKABLE, checkable) {
            self.menu()?.items_changed(false)?;
        }
        Ok(())
    }

    pub(crate) fn set_exclusive(&self, exclusive: bool) {
        self.set_flag(EXCLUSIVE, exclusive);
    }
    pub(crate) fn set_is_action_button(&self, action: bool) {
        self.set_flag(IS_ACTION, action);
    }

    pub(crate) fn set_checked(&self, checked: bool) -> Result<()> {
        if self.is_exclusive() {
            self.menu()?.exclusive_item_checked(self)
        } else {
            self.set_checked_int(checked)
        }
    }

    pub(super) fn set_checked_int(&self, checked: bool) -> Result<()> {
        if self.set_flag(CHECKED, checked) {
            self.menu()?.items_changed(false)?;
        }
        Ok(())
    }

    pub(crate) fn is_visible(&self) -> Result<bool> {
        let provider = self.action_provider();
        let checks_provider = provider
            .as_ref()
            .map_or(Ok(false), |provider| provider.overrides_item_visibility())?;
        if self.fields().flags & HIDDEN != 0 {
            return Ok(false);
        }
        if checks_provider {
            let current = self
                .action_provider()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            current.is_visible()
        } else {
            Ok(true)
        }
    }

    pub(super) fn set_visible_int(&self, shown: bool) -> bool {
        self.set_flag(HIDDEN, !shown)
    }

    pub(crate) fn set_visible(&self, shown: bool) -> Result<()> {
        if self.set_visible_int(shown) {
            self.menu()?.item_visibility_changed()?;
        }
        Ok(())
    }

    pub(crate) fn title(&self) -> Option<TextRef> {
        self.fields().title.clone()
    }

    pub(crate) fn title_condensed(&self) -> Option<TextRef> {
        let fields = self.fields();
        fields.condensed.clone().or_else(|| fields.title.clone())
    }

    pub(crate) fn set_title(&self, title: Option<TextRef>) -> Result<()> {
        let retired = std::mem::replace(&mut self.fields().title, title.clone());
        drop(retired);
        self.menu()?.items_changed(false)?;
        if let Some(submenu) = self.submenu() {
            submenu.set_header_title(title)?;
        }
        Ok(())
    }

    pub(crate) fn set_title_condensed(&self, title: Option<TextRef>) -> Result<()> {
        let retired = std::mem::replace(&mut self.fields().condensed, title);
        drop(retired);
        self.menu()?.items_changed(false)
    }

    pub(crate) fn content_description(&self) -> Option<TextRef> {
        self.fields().content_description.clone()
    }
    pub(crate) fn tooltip_text(&self) -> Option<TextRef> {
        self.fields().tooltip.clone()
    }

    pub(crate) fn set_content_description(&self, text: Option<TextRef>) -> Result<()> {
        let retired = std::mem::replace(&mut self.fields().content_description, text);
        drop(retired);
        self.menu()?.items_changed(false)
    }

    pub(crate) fn set_tooltip_text(&self, text: Option<TextRef>) -> Result<()> {
        let retired = std::mem::replace(&mut self.fields().tooltip, text);
        drop(retired);
        self.menu()?.items_changed(false)
    }

    pub(crate) fn submenu(&self) -> Option<Arc<MenuBuilder>> {
        self.fields().submenu.clone()
    }

    pub(super) fn has_submenu(&self) -> bool {
        self.fields().submenu.is_some()
    }

    /// # Safety
    /// Keep the same menu Context and the Drawable's callback on their original UI owner.
    pub(crate) unsafe fn icon(&self) -> Result<Option<DrawableReference>> {
        let (icon, resource) = {
            let fields = self.fields();
            (fields.icon.clone(), fields.icon_res)
        };
        let icon = if let Some(icon) = icon {
            Some(icon)
        } else if resource != 0 {
            let icon = unsafe { self.menu()?.context_drawable(resource)? };
            let retired = {
                let mut fields = self.fields();
                fields.icon_res = 0;
                std::mem::replace(&mut fields.icon, icon.clone())
            };
            drop(retired);
            icon
        } else {
            None
        };
        if let Some(icon) = &icon {
            let apply = {
                let fields = self.fields();
                fields.apply_icon_tint && (fields.icon_tint.is_some() || fields.icon_mode.is_some())
            };
            if apply {
                unsafe {
                    with_drawable(icon, |drawable| {
                        let drawable = drawable.mutate()?;
                        let tint = self.fields().icon_tint.clone();
                        if let Some(tint) = tint {
                            drawable.set_tint_list(tint)?;
                        }
                        // The tint-list setter may synchronously invalidate its View.
                        let mode = self.fields().icon_mode;
                        if let Some(mode) = mode {
                            drawable.set_tint_mode(mode, false)?;
                        }
                        Ok(())
                    })?;
                }
                self.fields().apply_icon_tint = false;
            }
        }
        Ok(icon)
    }

    pub(crate) fn set_icon(&self, icon: Option<DrawableReference>, resource: u32) -> Result<()> {
        let previous = {
            let mut fields = self.fields();
            fields.icon_res = resource;
            fields.apply_icon_tint = true;
            std::mem::replace(&mut fields.icon, icon)
        };
        drop(previous);
        self.menu()?.items_changed(false)
    }

    pub(crate) fn set_icon_tint(&self, tint: Option<ColorStateList>) -> Result<()> {
        let old = {
            let mut fields = self.fields();
            fields.apply_icon_tint = true;
            fields.icon_tint.replace(tint)
        };
        drop(old);
        self.menu()?.items_changed(false)
    }

    pub(crate) fn icon_tint(&self) -> Option<ColorStateList> {
        self.fields().icon_tint.clone().flatten()
    }

    pub(crate) fn set_icon_tint_mode(&self, mode: Option<i32>) -> Result<()> {
        {
            let mut fields = self.fields();
            fields.apply_icon_tint = true;
            fields.icon_mode = Some(mode);
        }
        self.menu()?.items_changed(false)
    }

    pub(crate) fn icon_tint_mode(&self) -> Option<i32> {
        self.fields().icon_mode.flatten()
    }

    pub(crate) fn should_show_icon(&self) -> Result<bool> {
        Ok(self.menu()?.optional_icons_visible())
    }

    pub(super) fn set_submenu(&self, submenu: Arc<MenuBuilder>) -> Result<()> {
        let previous = self.fields().submenu.replace(submenu.clone());
        drop(previous);
        submenu.set_header_title(self.title())
    }

    pub(crate) fn set_click_listener(&self, click: Option<Arc<ClickListener>>) {
        let retired = std::mem::replace(&mut self.fields().click, click);
        drop(retired);
    }

    pub(crate) fn set_callback(&self, callback: Option<Arc<ItemCallback>>) {
        let retired = std::mem::replace(&mut self.fields().callback, callback);
        drop(retired);
    }

    pub(super) fn intent(&self) -> Option<SharedReference> {
        self.fields().intent.clone()
    }

    pub(super) fn set_intent(&self, intent: Option<SharedReference>) {
        let previous = std::mem::replace(&mut self.fields().intent, intent);
        drop(previous);
    }

    pub(super) unsafe fn invoke(self: &Arc<Self>) -> Result<bool> {
        let click = self.fields().click.clone();
        if let Some(click) = click {
            if click(self)? {
                return Ok(true);
            }
        }
        let menu = self.menu()?;
        if menu.dispatch_selected(&menu, self)? {
            return Ok(true);
        }
        let callback = self.fields().callback.clone();
        if let Some(callback) = callback {
            callback()?;
            return Ok(true);
        }
        let intent = self.intent();
        if let Some(intent) = intent {
            use crate::native_activity::StartActivityError;
            match unsafe { menu.context().start_activity(intent.as_reference()) } {
                Ok(()) => return Ok(true),
                Err(StartActivityError::ActivityNotFound(_)) => {
                    crate::native_log_output::error(
                        crate::native_log_output::MAIN,
                        "MenuItemImpl",
                        "Can't find activity to handle intent; ignoring",
                    );
                }
                Err(StartActivityError::Failure(failure)) => return Err(failure),
            }
        }
        if let Some(provider) = self.action_provider() {
            return provider.perform_default_action();
        }
        Ok(false)
    }

    pub(crate) fn requires_action_button(&self) -> bool {
        self.fields().show & ALWAYS != 0
    }

    pub(crate) fn action_format_changed(&self) -> Result<()> {
        self.menu()?.action_request_changed()
    }
    pub(crate) fn requests_action_button(&self) -> bool {
        self.fields().show & IF_ROOM != 0
    }
    pub(crate) fn requires_overflow(&self) -> bool {
        self.fields().show & (ALWAYS | IF_ROOM) == 0
    }
    pub(crate) fn shows_text_as_action(&self) -> bool {
        self.fields().show & WITH_TEXT != 0
    }

    pub(crate) fn set_show_as_action(&self, flags: u32) -> Result<()> {
        if flags & (ALWAYS | IF_ROOM) == (ALWAYS | IF_ROOM) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                crate::native_view::declaration_name!(
                    "SHOW_AS_ACTION_ALWAYS, SHOW_AS_ACTION_IF_ROOM, and SHOW_AS_ACTION_NEVER are mutually exclusive."),
            )));
        }
        self.fields().show = flags;
        self.menu()?.action_request_changed()
    }

    pub(crate) fn action_provider(&self) -> Option<Arc<ActionProvider>> {
        self.fields().provider.clone()
    }

    pub(crate) fn set_action_provider(&self, provider: Option<Arc<ActionProvider>>) -> Result<()> {
        if let Some(old) = self.action_provider() {
            old.reset();
        }
        let retired = {
            let mut fields = self.fields();
            (
                fields.action_view.take(),
                std::mem::replace(&mut fields.provider, provider),
            )
        };
        drop(retired);
        self.menu()?.items_changed(true)?;
        if let Some(provider) = self.action_provider() {
            let menu = self.menu.clone();
            provider.set_visibility_listener(Some(Arc::new(move |_: bool| {
                if let Some(menu) = menu.upgrade() {
                    menu.item_visibility_changed()?;
                }
                Ok(())
            })));
        }
        Ok(())
    }

    pub(crate) fn action_view(self: &Arc<Self>) -> Result<Option<ViewBinding>> {
        let (view, provider) = {
            let fields = self.fields();
            (fields.action_view.clone(), fields.provider.clone())
        };
        if view.is_some() {
            return Ok(view);
        }
        if let Some(provider) = provider {
            let view = provider.create_action_view(Some(self))?;
            let retired = std::mem::replace(&mut self.fields().action_view, view.clone());
            drop(retired);
            return Ok(view);
        }
        Ok(None)
    }

    pub(crate) fn set_action_expand_listener(
        &self,
        listener: Option<Arc<dyn ActionExpandListener>>,
    ) {
        let retired = std::mem::replace(&mut self.fields().expand_listener, listener);
        drop(retired);
    }

    pub(crate) fn has_collapsible_action_view(self: &Arc<Self>) -> Result<bool> {
        let collapsible = self.fields().show & COLLAPSE_ACTION_VIEW != 0;
        if collapsible {
            Ok(self.action_view()?.is_some())
        } else {
            Ok(false)
        }
    }

    pub(crate) fn expand_action_view(self: &Arc<Self>) -> Result<bool> {
        if !self.has_collapsible_action_view()? {
            return Ok(false);
        }
        let listener = self.fields().expand_listener.clone();
        if let Some(listener) = listener {
            if !listener.expand(self)? {
                return Ok(false);
            }
        }
        self.menu()?.expand(self)
    }

    pub(crate) fn collapse_action_view(self: &Arc<Self>) -> Result<bool> {
        let (collapsible, view, listener) = {
            let fields = self.fields();
            (
                fields.show & COLLAPSE_ACTION_VIEW != 0,
                fields.action_view.is_some(),
                fields.expand_listener.clone(),
            )
        };
        if !collapsible {
            return Ok(false);
        }
        if !view {
            return Ok(true);
        }
        if let Some(listener) = listener {
            if !listener.collapse(self)? {
                return Ok(false);
            }
        }
        self.menu()?.collapse(self)
    }

    pub(crate) fn is_action_view_expanded(&self) -> bool {
        self.fields().expanded
    }
    pub(crate) fn set_action_view_expanded(&self, expanded: bool) -> Result<()> {
        self.fields().expanded = expanded;
        self.menu()?.items_changed(false)
    }

    pub(crate) fn numeric_shortcut(&self) -> (u16, i32) {
        self.fields().numeric
    }
    pub(crate) fn alphabetic_shortcut(&self) -> (u16, i32) {
        self.fields().alphabetic
    }

    pub(crate) fn set_numeric_shortcut(&self, character: u16, modifiers: i32) -> Result<()> {
        let changed = {
            let mut fields = self.fields();
            let changed = fields.numeric != (character, modifiers);
            if changed {
                fields.numeric = (character, KeyEvent::normalize_meta_state(modifiers));
            }
            changed
        };
        if changed {
            self.menu()?.items_changed(false)?;
        }
        Ok(())
    }

    pub(crate) fn set_alphabetic_shortcut(&self, character: u16, modifiers: i32) -> Result<()> {
        let changed = {
            let mut fields = self.fields();
            let changed = fields.alphabetic != (character, modifiers);
            if changed {
                fields.alphabetic = (
                    lowercase(character),
                    KeyEvent::normalize_meta_state(modifiers),
                );
            }
            changed
        };
        if changed {
            self.menu()?.items_changed(false)?;
        }
        Ok(())
    }

    pub(crate) fn set_shortcuts(&self, numeric: (u16, i32), alphabetic: (u16, i32)) -> Result<()> {
        {
            let mut fields = self.fields();
            fields.numeric = (numeric.0, KeyEvent::normalize_meta_state(numeric.1));
            fields.alphabetic = (
                lowercase(alphabetic.0),
                KeyEvent::normalize_meta_state(alphabetic.1),
            );
        }
        self.menu()?.items_changed(false)
    }

    pub(super) fn shortcut(&self) -> Result<(u16, i32)> {
        if self.menu()?.is_qwerty() {
            Ok(self.alphabetic_shortcut())
        } else {
            Ok(self.numeric_shortcut())
        }
    }

    pub(super) fn should_show_shortcut(&self) -> Result<bool> {
        Ok(self.menu()?.shortcuts_visible() && self.shortcut()?.0 != 0)
    }

    pub(super) unsafe fn shortcut_label(&self) -> Result<Vec<u16>> {
        use super::r;
        let (character, modifiers) = self.shortcut()?;
        if character == 0 {
            return Ok(Vec::new());
        }
        let menu = self.menu()?;
        let context = menu.context();
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = unsafe {
            ViewConfiguration::get(
                context.as_ref(),
                &ConstructorResources::framework().configuration,
            )?
        };
        let mut label = Vec::new();
        let mut append = |resource, present| -> Result<()> {
            let value =
                unsafe { crate::native_system_resources::resources_text(&resources, resource)? }
                    .text()
                    .string_value()?;
            if present {
                label.extend_from_slice(&value);
            }
            Ok(())
        };
        if configuration.has_permanent_menu_key() {
            append(r::PREPEND_SHORTCUT, true)?;
        }
        for (flag, string) in [
            (0x10000, r::META_SHORTCUT),
            (0x1000, r::CTRL_SHORTCUT),
            (2, r::ALT_SHORTCUT),
            (1, r::SHIFT_SHORTCUT),
            (4, r::SYM_SHORTCUT),
            (8, r::FUNCTION_SHORTCUT),
        ] {
            append(string, modifiers & flag == flag)?;
        }
        match character {
            10 => append(r::ENTER_SHORTCUT, true)?,
            8 => append(r::DELETE_SHORTCUT, true)?,
            32 => append(r::SPACE_SHORTCUT, true)?,
            value => label.push(value),
        }
        Ok(label)
    }

    pub(crate) unsafe fn set_action_layout(&self, resource: u32) -> Result<()> {
        use crate::native_view::{ConstructorResources, ViewObject};
        let menu = self.menu()?;
        let context = menu.context();
        let inflater = unsafe { super::popup::inflater(context.as_ref())? };
        let ids = ConstructorResources::framework();
        let parent = unsafe {
            crate::native_linear_layout::LinearLayout::new_context(context.clone(), &ids)?
        };
        let root = parent.inherited_view().reference()?;
        let view = unsafe { inflater.inflate(resource, Some(root), false, &ids)? };
        self.set_action_view(Some(view.inward_binding()))
    }

    pub(crate) fn set_action_view(&self, view: Option<ViewBinding>) -> Result<()> {
        let retired = {
            let mut fields = self.fields();
            (
                std::mem::replace(&mut fields.action_view, view.clone()),
                fields.provider.take(),
            )
        };
        drop(retired);
        if let Some(view) = view {
            let view = view.inherited_view();
            if view.id() == -1 && self.id > 0 {
                view.set_id(self.id);
            }
        }
        self.menu()?.action_request_changed()
    }
}

fn lowercase(character: u16) -> u16 {
    crate::native_character_client::lower_char(character)
}
