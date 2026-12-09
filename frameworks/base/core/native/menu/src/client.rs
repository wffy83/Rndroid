// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/MenuInflater.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/PopupMenu.java
//   Copyright (C) 2010 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/view/menu/MenuItemImpl.java
//   Copyright (C) 2006 The Android Open Source Project

//! Safe owner-thread access to the original Framework menus and PopupMenu.
#![deny(unsafe_op_in_unsafe_fn)]

#[path = "sdk_abi.rs"]
mod abi;
#[path = "declarations_client.rs"]
mod declarations;
#[path = "provider_client.rs"]
mod provider;

pub use declarations::{MenuDeclarations, MenuOnClick};
#[doc(hidden)]
pub use declarations::{emit_menu_provider, emit_menu_view};
pub(crate) use declarations::with_declaration;
pub use provider::{ActionExpandListener, ActionProvider, ActionProviderCallbacks};

pub use abi::ShortcutKey;
pub(crate) use abi::{MenuDeclaration, MenuItemClick};
use abi::{
    CreateContextMenu, ItemCommand, ItemQuery, ItemText, MenuCommand, MenuQuery,
    PopupDismiss, Shortcut, Titles,
};

use crate::{item_listener_abi::TouchInvoke, ConstructorContext, ScopedViewResult, TouchListener, View, ViewObjectResult, ViewResult};
use native_application_abi::Reference;
use native_color_state_list_client::ColorStateList;
use native_drawable_client::{class_abi::DrawableValue, Drawable};
use native_handler_runtime::CallbackFailure;
use native_key_event_client::BorrowedKeyEvent;
use native_spannable_client::CharSequence;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    ops::Deref,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Keeps existing items in the group when adding resolved Intent choices.
pub const FLAG_APPEND_TO_GROUP: i32 = 1;

/// The same PopupMenu and its menu on the constructing UI thread.
#[derive(Clone)]
pub struct PopupMenu(Reference);

impl PopupMenu {
    /// Creates a menu with the Context's popup menu theme.
    pub fn new(context: &ConstructorContext, anchor: Option<&View<'_>>) -> Result<Self> {
        Self::styled(context, anchor, 0, None, None)
    }

    /// Creates a menu with the Context's popup menu theme and a drop-down gravity.
    pub fn with_gravity(
        context: &ConstructorContext,
        anchor: Option<&View<'_>>,
        gravity: i32,
    ) -> Result<Self> {
        Self::styled(context, anchor, gravity, None, None)
    }

    /// Creates a menu with an explicit style attribute and fallback style.
    pub fn with_style(
        context: &ConstructorContext,
        anchor: Option<&View<'_>>,
        gravity: i32,
        style: u32,
        fallback: u32,
    ) -> Result<Self> {
        Self::styled(context, anchor, gravity, Some([style, fallback]), None)
    }

    /// Creates a popup whose inflater can resolve the component's named declarations.
    pub fn with_declarations<T: MenuDeclarations>(
        context: &ConstructorContext,
        anchor: Option<&View<'_>>,
        gravity: i32,
        style: Option<[u32; 2]>,
        owner: Rc<T>,
    ) -> Result<Self> {
        declarations::with_declaration(owner, |declaration| {
            Self::styled(context, anchor, gravity, style, Some(declaration))
        })
    }

    fn styled(
        context: &ConstructorContext,
        anchor: Option<&View<'_>>,
        gravity: i32,
        style: Option<[u32; 2]>,
        declared: Option<&MenuDeclaration<'_, ConstructorContext>>,
    ) -> Result<Self> {
        let [attr, fallback] = style.unwrap_or_default();
        receive(|output| unsafe {
            native_popup_menu_sdk_new(
                context,
                anchor.map(|view| view.as_reference()),
                gravity,
                style.is_some(),
                attr,
                fallback,
                declared,
                output,
            )
        })
        .map(Self)
    }

    /// Retrieves the menu used by this popup.
    pub fn menu(&self) -> Result<Menu> {
        receive(|output| unsafe { native_popup_menu_sdk_menu(&self.0, output) }).map(Menu)
    }

    /// Creates the same Context's menu inflater.
    pub fn menu_inflater(&self) -> Result<MenuInflater> {
        receive(|output| unsafe { native_popup_menu_sdk_inflater(&self.0, output) })
            .map(MenuInflater)
    }

    /// Inflates items from the given menu XML into this popup.
    pub fn inflate(&self, resource: u32) -> Result<()> {
        check(unsafe { native_popup_menu_sdk_inflate(&self.0, resource) })
    }

    /// Shows the anchored menu. A missing anchor reports an illegal state.
    pub fn show(&self) -> Result<()> {
        check(unsafe { native_popup_menu_sdk_show(&self.0, true) })
    }

    /// Dismisses this popup if it is showing.
    pub fn dismiss(&self) -> Result<()> {
        check(unsafe { native_popup_menu_sdk_show(&self.0, false) })
    }

    /// Returns the requested gravity.
    pub fn gravity(&self) -> Result<i32> {
        receive(|output| unsafe { native_popup_menu_sdk_gravity(&self.0, output) })
    }

    /// Changes the gravity used the next time the popup opens.
    pub fn set_gravity(&self, gravity: i32) -> Result<()> {
        check(unsafe { native_popup_menu_sdk_set_gravity(&self.0, gravity) })
    }

    /// Reserves icon space for the popup's rows.
    pub fn set_force_show_icon(&self, force: bool) -> Result<()> {
        check(unsafe { native_popup_menu_sdk_force_icon(&self.0, force) })
    }

    /// Supplies the original touch listener that opens the menu during a drag.
    pub fn drag_to_open_listener(&self) -> Result<TouchListener> {
        let mut listener = MaybeUninit::uninit();
        let mut invoke = MaybeUninit::uninit();
        let mut source = MaybeUninit::uninit();
        unsafe {
            check(native_popup_menu_sdk_drag_listener(
                &self.0,
                listener.as_mut_ptr(),
                invoke.as_mut_ptr(),
                source.as_mut_ptr(),
            ))?;
            Ok(TouchListener::from_framework(
                listener.assume_init(),
                invoke.assume_init(),
                source.assume_init(),
            ))
        }
    }

    /// Installs or clears the popup-wide item selection callback.
    pub fn set_on_item_click<F>(&self, callback: Option<Rc<F>>) -> Result<()>
    where
        F: Fn(&MenuItem) -> Result<bool> + 'static,
    {
        item_click(callback, |descriptor| unsafe {
            native_popup_menu_sdk_click(&self.0, descriptor)
        })
    }

    /// Installs or clears the callback receiving the dismissed PopupMenu.
    pub fn set_on_dismiss<F>(&self, callback: Option<Rc<F>>) -> Result<()>
    where
        F: Fn(&PopupMenu) -> Result<()> + 'static,
    {
        let instance = callback.map(callback_reference);
        let descriptor = instance.as_ref().map(|instance| PopupDismiss {
            instance,
            call: dismiss_call::<F>,
        });
        check(unsafe { native_popup_menu_sdk_dismiss(&self.0, descriptor.as_ref()) })
    }
}

/// The original mutable Menu, including the menu of a popup or submenu.
#[derive(Clone)]
pub struct Menu(Reference);

impl Menu {
    pub(crate) fn from_owner(reference: Reference) -> Self { Self(reference) }
    /// Borrows this opaque Menu for SDK calls on its owner.
    #[doc(hidden)]
    pub fn as_reference(&self) -> &Reference { &self.0 }
    /// # Safety
    /// The Framework has issued this exact original Menu to a synchronous APP callback.
    #[doc(hidden)]
    pub unsafe fn from_callback_reference(reference: &Reference) -> Self { Self(reference.clone()) }

    /// Adds a row with the supplied id, group and category ordering.
    pub fn add(
        &self,
        group: i32,
        id: i32,
        order: i32,
        title: Option<&CharSequence>,
    ) -> Result<MenuItem> {
        self.add_inner(group, id, order, sequence(title), false)
            .map(MenuItem)
    }

    /// Adds a row with a title resolved from this Menu's Context resources.
    pub fn add_resource(&self, group: i32, id: i32, order: i32, title: u32) -> Result<MenuItem> {
        self.add_inner(group, id, order, resource(title), false)
            .map(MenuItem)
    }

    /// Adds the original PackageManager's resolved activities and fills the requested specific slots.
    #[allow(clippy::too_many_arguments)] // The original Menu method exposes these separate inputs.
    pub fn add_intent_options(&self, group: i32, id: i32, order: i32,
        caller: Option<&native_component_name_sdk::ComponentName>, specifics: Option<&[Option<&native_intent_sdk::Intent>]>,
        intent: Option<&native_intent_sdk::Intent>, flags: i32, output: Option<&mut [Option<MenuItem>]>) -> Result<i32> {
        extern "C" {
            fn native_menu_sdk_add_intent_options(input: &Reference, group: i32, id: i32, order: i32,
                caller: Option<&Reference>, specifics: *const Option<&Reference>, specific_count: usize,
                base: Option<&Reference>, flags: i32, context: *mut c_void,
                receive: Option<unsafe extern "C" fn(*mut c_void, i32, Reference) -> *mut c_void>,
                count: *mut i32) -> *mut c_void;
        }
        // API: M:android.view.Menu#addIntentOptions(int,int,int,android.content.ComponentName,android.content.Intent[],android.content.Intent,int,android.view.MenuItem[])
        unsafe extern "C" fn receive_option(context: *mut c_void, index: i32, item: Reference) -> *mut c_void {
            let output = unsafe { &mut *context.cast::<&mut [Option<MenuItem>]>() };
            let Some(slot) = output.get_mut(index as usize) else {
                return native_throwable_sdk::array_index_out_of_bounds(index).into_owned_handle();
            };
            *slot = Some(MenuItem(item));
            ptr::null_mut()
        }
        let specifics: Option<Vec<_>> = specifics.map(|intents| intents.iter().map(|intent|
            intent.map(native_intent_sdk::Intent::as_reference)).collect());
        let mut output = output;
        let (context, receiver) = match output.as_mut() {
            Some(output) => (ptr::from_mut(output).cast(), Some(receive_option as unsafe extern "C" fn(_, _, _) -> _)),
            None => (ptr::null_mut(), None),
        };
        receive(|count| unsafe { native_menu_sdk_add_intent_options(&self.0, group, id, order,
            caller.map(native_component_name_sdk::ComponentName::as_reference),
            specifics.as_ref().map_or(ptr::null(), |items| items.as_ptr()),
            specifics.as_ref().map_or(0, Vec::len), intent.map(native_intent_sdk::Intent::as_reference),
            flags, context, receiver, count) })
    }

    /// Adds a row and its submenu using the supplied title.
    pub fn add_submenu(
        &self,
        group: i32,
        id: i32,
        order: i32,
        title: Option<&CharSequence>,
    ) -> Result<SubMenu> {
        self.add_inner(group, id, order, sequence(title), true)
            .map(|menu| SubMenu(Menu(menu)))
    }

    /// Adds a row and its submenu using a resource title.
    pub fn add_submenu_resource(
        &self,
        group: i32,
        id: i32,
        order: i32,
        title: u32,
    ) -> Result<SubMenu> {
        self.add_inner(group, id, order, resource(title), true)
            .map(|menu| SubMenu(Menu(menu)))
    }

    fn add_inner(
        &self,
        group: i32,
        id: i32,
        order: i32,
        value: Titles<'_>,
        submenu: bool,
    ) -> Result<Reference> {
        receive(|output| unsafe {
            native_menu_sdk_add(&self.0, group, id, order, value, submenu, output)
        })
    }

    /// Returns an item at the original ordered index.
    pub fn item(&self, index: i32) -> Result<MenuItem> {
        let mut present = false;
        receive(|output| unsafe {
            native_menu_sdk_item(&self.0, false, false, index, &mut present, output)
        })
        .map(MenuItem)
    }

    /// Finds an item by id, also searching submenus.
    pub fn find_item(&self, id: i32) -> Result<Option<MenuItem>> {
        receive_optional(|present, output| unsafe {
            native_menu_sdk_item(&self.0, true, false, id, present, output)
        })
        .map(|value| value.map(MenuItem))
    }

    /// The number of immediate items in this menu.
    pub fn size(&self) -> Result<i32> {
        self.query(MenuQuery::Size)
    }

    /// Reports whether this menu has visible items.
    pub fn has_visible_items(&self) -> Result<bool> {
        self.query(MenuQuery::HasVisibleItems)
            .map(|value| value != 0)
    }

    fn query(&self, query: MenuQuery) -> Result<i32> {
        receive(|output| unsafe { native_menu_sdk_query(&self.0, query as u32, output) })
    }

    /// Removes all items.
    pub fn clear(&self) -> Result<()> {
        self.command(MenuCommand::Clear, 0, false, false)
    }

    /// Closes this menu and its shown submenus.
    pub fn close(&self) -> Result<()> {
        self.command(MenuCommand::Close, 0, false, false)
    }

    /// Removes the immediate item with this id, if present.
    pub fn remove_item(&self, id: i32) -> Result<()> {
        self.command(MenuCommand::RemoveItem, id, false, false)
    }

    /// Removes the items in this group.
    pub fn remove_group(&self, group: i32) -> Result<()> {
        self.command(MenuCommand::RemoveGroup, group, false, false)
    }

    /// Sets group selection behavior, including radio-style exclusivity.
    pub fn set_group_checkable(&self, group: i32, checkable: bool, exclusive: bool) -> Result<()> {
        self.command(MenuCommand::GroupCheckable, group, checkable, exclusive)
    }

    /// Sets the visibility of the items in this group.
    pub fn set_group_visible(&self, group: i32, visible: bool) -> Result<()> {
        self.command(MenuCommand::GroupVisible, group, visible, false)
    }

    /// Sets whether items in this group are enabled.
    pub fn set_group_enabled(&self, group: i32, enabled: bool) -> Result<()> {
        self.command(MenuCommand::GroupEnabled, group, enabled, false)
    }

    /// Configures dividers between adjacent groups.
    pub fn set_group_divider_enabled(&self, enabled: bool) -> Result<()> {
        self.command(MenuCommand::GroupDivider, 0, enabled, false)
    }

    /// Selects alphabetic rather than numeric shortcut matching.
    pub fn set_qwerty_mode(&self, enabled: bool) -> Result<()> {
        self.command(MenuCommand::Qwerty, 0, enabled, false)
    }

    fn command(&self, code: MenuCommand, id: i32, value: bool, exclusive: bool) -> Result<()> {
        check(unsafe { native_menu_sdk_command(&self.0, code as u32, id, value, exclusive) })
    }

    /// Invokes the menu item found by its id.
    pub fn perform_identifier_action(&self, id: i32, flags: i32) -> Result<bool> {
        receive(|output| unsafe {
            native_menu_sdk_action(&self.0, id, flags, ptr::null(), true, false, output)
        })
    }

    /// Dispatches the shortcut matching the same borrowed KeyEvent.
    pub fn perform_shortcut(
        &self,
        code: i32,
        event: BorrowedKeyEvent<'_>,
        flags: i32,
    ) -> Result<bool> {
        receive(|output| unsafe {
            native_menu_sdk_action(&self.0, code, flags, event.as_raw(), false, false, output)
        })
    }

    /// Reports whether the event matches a menu shortcut.
    pub fn is_shortcut_key(&self, code: i32, event: BorrowedKeyEvent<'_>) -> Result<bool> {
        receive(|output| unsafe {
            native_menu_sdk_action(&self.0, code, 0, event.as_raw(), false, true, output)
        })
    }
}

/// A Menu owned by an item in its parent menu.
#[derive(Clone)]
pub struct SubMenu(Menu);

/// A context menu populated by the original View and its parents.
pub struct ContextMenu(Menu);

impl Deref for ContextMenu {
    type Target = Menu;
    fn deref(&self) -> &Menu { &self.0 }
}

impl ContextMenu {
    /// # Safety
    /// This reference is the original ContextMenu supplied to the synchronous callback.
    #[doc(hidden)]
    pub unsafe fn from_callback_reference(reference: &Reference) -> Self {
        Self(Menu(reference.clone()))
    }

    /// Removes this context menu's header.
    pub fn clear_header(&self) -> Result<()> {
        check(unsafe { native_submenu_sdk_clear_header(&self.0 .0) })
    }

    /// Sets its custom title.
    pub fn set_header_title(&self, value: Option<&CharSequence>) -> Result<&Self> {
        check(unsafe { native_submenu_sdk_header_title(&self.0 .0, sequence(value)) })?;
        Ok(self)
    }

    /// Resolves a header title from the menu's Context.
    pub fn set_header_title_resource(&self, id: u32) -> Result<&Self> {
        check(unsafe { native_submenu_sdk_header_title(&self.0 .0, resource(id)) })?;
        Ok(self)
    }

    /// Sets the Drawable used in the menu header.
    pub fn set_header_icon(&self, icon: Option<&Drawable>) -> Result<&Self> {
        check(unsafe { native_submenu_sdk_header_icon(&self.0 .0, icon.map(Drawable::as_reference), 0, false) })?;
        Ok(self)
    }

    /// Resolves the header icon from the menu's Context.
    pub fn set_header_icon_resource(&self, id: u32) -> Result<&Self> {
        check(unsafe { native_submenu_sdk_header_icon(&self.0 .0, None, id, true) })?;
        Ok(self)
    }

    /// Uses the same supplied View as the custom header.
    pub fn set_header_view(&self, view: Option<&View<'_>>) -> Result<&Self> {
        check(unsafe { native_submenu_sdk_header_view(&self.0 .0, view.map(View::as_reference)) })?;
        Ok(self)
    }
}

/// The original context associated with an item when it was added.
#[derive(Clone)]
#[non_exhaustive]
pub enum ContextMenuInfo {
    /// AdapterView supplied the original row, position and item id.
    Adapter(AdapterContextMenuInfo),
}

impl ContextMenuInfo {
    /// # Safety
    /// The Framework supplied this original adapter context to the callback.
    #[doc(hidden)]
    pub unsafe fn from_callback_reference(reference: &Reference) -> Self {
        Self::Adapter(AdapterContextMenuInfo(reference.clone()))
    }
}

/// Shared `AdapterView.AdapterContextMenuInfo` and its three mutable fields.
#[derive(Clone)]
pub struct AdapterContextMenuInfo(Reference);

impl AdapterContextMenuInfo {
    /// Creates row context for the supplied View, position and id.
    pub fn new(view: Option<&View<'_>>, position: i32, id: i64) -> Result<Self> {
        receive(|output| unsafe { native_adapter_context_menu_info_sdk_new(view.map(View::as_reference), position, id, output) }).map(Self)
    }

    /// Returns the original row View while independently retaining it.
    pub fn target_view(&self) -> Result<Option<ViewResult>> {
        receive_optional(|present, output| unsafe {
            native_adapter_context_menu_info_sdk_target(&self.0, false, None, present, output)
        }).map(|value| value.map(ViewResult::from_owned))
    }

    /// Updates the target seen by all handles for this context.
    pub fn set_target_view(&self, view: Option<&View<'_>>) -> Result<()> {
        check(unsafe { native_adapter_context_menu_info_sdk_target(&self.0, true,
            view.map(View::as_reference), ptr::null_mut(), ptr::null_mut()) })
    }

    /// Reads the adapter position captured at opening.
    pub fn position(&self) -> Result<i32> { self.index(false).map(|position| position as i32) }
    /// Changes the stored position.
    pub fn set_position(&self, position: i32) -> Result<()> { self.set_index(false, i64::from(position)) }
    /// Reads the adapter row id captured at opening.
    pub fn id(&self) -> Result<i64> { self.index(true) }
    /// Changes the stored row id.
    pub fn set_id(&self, id: i64) -> Result<()> { self.set_index(true, id) }

    fn index(&self, id: bool) -> Result<i64> {
        receive(|output| unsafe { native_adapter_context_menu_info_sdk_index(&self.0, id, None, output) })
    }

    fn set_index(&self, id: bool, value: i64) -> Result<()> {
        check(unsafe { native_adapter_context_menu_info_sdk_index(&self.0, id, Some(&value), ptr::null_mut()) })
    }
}

impl View<'_> {
    /// Populates the supplied menu on this View and its current parents.
    pub fn create_context_menu(&self, menu: &ContextMenu) -> Result<()> {
        check(unsafe { native_view_sdk_create_context_menu(self.as_reference(), &menu.0 .0) })
    }

    /// Shows a context menu for this View through its original parent.
    pub fn show_context_menu(&self) -> Result<bool> {
        receive(|output| unsafe { native_view_sdk_show_context_menu(self.as_reference(), None, output) })
    }

    /// Shows its context menu at View-relative coordinates.
    pub fn show_context_menu_at(&self, x: f32, y: f32) -> Result<bool> {
        receive(|output| unsafe { native_view_sdk_show_context_menu(self.as_reference(), Some(&[x, y]), output) })
    }

    /// Shows a child's context menu through this ViewGroup.
    pub fn show_context_menu_for_child(&self, child: Option<&View<'_>>) -> Result<bool> {
        self.child_context_menu(child, None, false)
    }

    /// Shows a child's context menu with the original child-relative coordinates.
    pub fn show_context_menu_for_child_at(&self, child: Option<&View<'_>>, x: f32, y: f32) -> Result<bool> {
        self.child_context_menu(child, Some([x, y]), false)
    }

    /// Calls the native superclass from a declared ViewGroup's legacy override.
    pub fn super_show_context_menu_for_child(&self, child: Option<&View<'_>>) -> Result<bool> {
        self.child_context_menu(child, None, true)
    }

    /// Calls the native superclass from a declared ViewGroup's coordinate override.
    pub fn super_show_context_menu_for_child_at(&self, child: Option<&View<'_>>, x: f32, y: f32) -> Result<bool> {
        self.child_context_menu(child, Some([x, y]), true)
    }

    fn child_context_menu(&self, child: Option<&View<'_>>, point: Option<[f32; 2]>, superclass: bool) -> Result<bool> {
        receive(|output| unsafe {
            native_view_group_sdk_show_context_menu_for_child(
                self.as_reference(), child.map(View::as_reference), point.as_ref(), superclass, output,
            )
        })
    }

    /// Installs or clears the View's context-menu creation listener.
    pub fn set_on_create_context_menu_listener<F>(&self, listener: Option<Rc<F>>) -> Result<()>
    where F: Fn(&ContextMenu, &ScopedViewResult<'_>, Option<&ContextMenuInfo>) -> Result<()> + 'static,
    {
        let instance = listener.map(callback_reference);
        let callback = instance.as_ref().map(|instance| CreateContextMenu { instance, call: create_context_menu_call::<F> });
        check(unsafe { native_view_sdk_context_menu_listener(self.as_reference(), callback.as_ref()) })
    }
}

impl Deref for SubMenu {
    type Target = Menu;

    fn deref(&self) -> &Menu {
        &self.0
    }
}

impl SubMenu {
    /// Removes the custom header from this submenu.
    pub fn clear_header(&self) -> Result<()> {
        check(unsafe { native_submenu_sdk_clear_header(&self.0 .0) })
    }

    /// Sets the title of the submenu header.
    pub fn set_header_title(&self, value: Option<&CharSequence>) -> Result<()> {
        check(unsafe { native_submenu_sdk_header_title(&self.0 .0, sequence(value)) })
    }

    /// Sets the header title from this submenu's Context resources.
    pub fn set_header_title_resource(&self, id: u32) -> Result<()> {
        check(unsafe { native_submenu_sdk_header_title(&self.0 .0, resource(id)) })
    }

    /// Sets the icon of the submenu header.
    pub fn set_header_icon(&self, icon: Option<&Drawable>) -> Result<()> {
        check(unsafe {
            native_submenu_sdk_header_icon(&self.0 .0, icon.map(Drawable::as_reference), 0, false)
        })
    }

    /// Resolves the header icon from this submenu's Context.
    pub fn set_header_icon_resource(&self, id: u32) -> Result<()> {
        check(unsafe { native_submenu_sdk_header_icon(&self.0 .0, None, id, true) })
    }

    /// Supplies the original custom View for this submenu header.
    pub fn set_header_view(&self, view: Option<&View<'_>>) -> Result<()> {
        check(unsafe {
            native_submenu_sdk_header_view(&self.0 .0, view.map(|view| view.as_reference()))
        })
    }

    /// Returns the parent menu's row that opens this submenu.
    pub fn parent_item(&self) -> Result<MenuItem> {
        let mut present = false;
        receive(|output| unsafe {
            native_menu_sdk_item(&self.0 .0, false, true, 0, &mut present, output)
        })
        .map(MenuItem)
    }

    /// Sets the icon on the parent menu's row.
    pub fn set_icon(&self, drawable: Option<&Drawable>) -> Result<()> {
        self.parent_item()?.set_icon(drawable)
    }

    /// Sets the resource icon on the parent menu's row.
    pub fn set_icon_resource(&self, resource: u32) -> Result<()> {
        self.parent_item()?.set_icon_resource(resource)
    }
}

/// The same original MenuItem in its owning menu.
#[derive(Clone)]
pub struct MenuItem(Reference);

impl MenuItem {
    /// Borrows the original MenuItem for the paired typed SDK boundary.
    #[doc(hidden)]
    pub fn as_reference(&self) -> &Reference { &self.0 }

    /// # Safety
    /// The Framework has issued this exact MenuItem to a synchronous APP callback.
    #[doc(hidden)]
    pub unsafe fn from_callback_reference(reference: &Reference) -> Self { Self(reference.clone()) }

    /// Returns the original row info this item received when it was added.
    pub fn menu_info(&self) -> Result<Option<ContextMenuInfo>> {
        receive_optional(|present, output| unsafe { native_menu_item_sdk_context_info(&self.0, present, output) })
            .map(|info| info.map(|reference| ContextMenuInfo::Adapter(AdapterContextMenuInfo(reference))))
    }

    /// Shows the item only in overflow.
    pub const SHOW_AS_ACTION_NEVER: u32 = 0;
    /// Shows the item as an action when space permits.
    pub const SHOW_AS_ACTION_IF_ROOM: u32 = 1;
    /// Requests the item as an action.
    pub const SHOW_AS_ACTION_ALWAYS: u32 = 2;
    /// Requests text with the action icon.
    pub const SHOW_AS_ACTION_WITH_TEXT: u32 = 4;
    /// Allows expansion of this item's action view.
    pub const SHOW_AS_ACTION_COLLAPSE_ACTION_VIEW: u32 = 8;

    fn query(&self, query: ItemQuery) -> Result<i32> {
        receive(|output| unsafe { native_menu_item_sdk_query(&self.0, query as u32, output) })
    }

    fn command(&self, command: ItemCommand, value: i32) -> Result<bool> {
        receive(|output| unsafe {
            native_menu_item_sdk_command(&self.0, command as u32, value, output)
        })
    }

    fn text(&self, field: ItemText) -> Result<Option<CharSequence>> {
        receive_optional(|present, output| unsafe {
            native_menu_item_sdk_text(&self.0, field as u32, present, output)
        })
        .map(|value| value.map(|text| unsafe { CharSequence::from_reference(text) }))
    }

    fn set_text(&self, field: ItemText, value: Titles<'_>) -> Result<()> {
        check(unsafe { native_menu_item_sdk_set_text(&self.0, field as u32, value) })
    }

    /// Returns the item id.
    pub fn id(&self) -> Result<i32> {
        self.query(ItemQuery::Id)
    }

    /// Returns the owning group id.
    pub fn group(&self) -> Result<i32> {
        self.query(ItemQuery::Group)
    }

    /// Returns the requested ordering value.
    pub fn order(&self) -> Result<i32> {
        self.query(ItemQuery::Order)
    }

    /// Reports visibility including the action provider.
    pub fn is_visible(&self) -> Result<bool> {
        self.query(ItemQuery::Visible).map(|value| value != 0)
    }

    /// Reports whether the item can be invoked.
    pub fn is_enabled(&self) -> Result<bool> {
        self.query(ItemQuery::Enabled).map(|value| value != 0)
    }

    /// Reports whether the item can be checked.
    pub fn is_checkable(&self) -> Result<bool> {
        self.query(ItemQuery::Checkable).map(|value| value != 0)
    }

    /// Reports the checked state.
    pub fn is_checked(&self) -> Result<bool> {
        self.query(ItemQuery::Checked).map(|value| value != 0)
    }

    /// Reports whether the action view is expanded.
    pub fn is_action_view_expanded(&self) -> Result<bool> {
        self.query(ItemQuery::ActionViewExpanded)
            .map(|value| value != 0)
    }

    /// Reports whether this item already owns a submenu.
    pub fn has_submenu(&self) -> Result<bool> {
        self.query(ItemQuery::HasSubMenu).map(|present| present != 0)
    }

    /// Changes this item’s visibility.
    pub fn set_visible(&self, value: bool) -> Result<()> {
        self.command(ItemCommand::Visible, i32::from(value))
            .map(|_| ())
    }

    /// Changes whether this item can be invoked.
    pub fn set_enabled(&self, value: bool) -> Result<()> {
        self.command(ItemCommand::Enabled, i32::from(value))
            .map(|_| ())
    }

    /// Changes whether this item can be checked.
    pub fn set_checkable(&self, value: bool) -> Result<()> {
        self.command(ItemCommand::Checkable, i32::from(value))
            .map(|_| ())
    }

    /// Updates the checked state within the owning group.
    pub fn set_checked(&self, value: bool) -> Result<()> {
        self.command(ItemCommand::Checked, i32::from(value))
            .map(|_| ())
    }

    /// Returns the item title as the original CharSequence.
    pub fn title(&self) -> Result<Option<CharSequence>> {
        self.text(ItemText::Title)
    }

    /// Sets the item title.
    pub fn set_title(&self, value: Option<&CharSequence>) -> Result<()> {
        self.set_text(ItemText::Title, sequence(value))
    }

    /// Returns the condensed title as the original CharSequence.
    pub fn condensed_title(&self) -> Result<Option<CharSequence>> {
        self.text(ItemText::CondensedTitle)
    }

    /// Sets the condensed title.
    pub fn set_condensed_title(&self, value: Option<&CharSequence>) -> Result<()> {
        self.set_text(ItemText::CondensedTitle, sequence(value))
    }

    /// Returns the content description as the original CharSequence.
    pub fn content_description(&self) -> Result<Option<CharSequence>> {
        self.text(ItemText::ContentDescription)
    }

    /// Sets the content description.
    pub fn set_content_description(&self, value: Option<&CharSequence>) -> Result<()> {
        self.set_text(ItemText::ContentDescription, sequence(value))
    }

    /// Returns the tooltip text as the original CharSequence.
    pub fn tooltip(&self) -> Result<Option<CharSequence>> {
        self.text(ItemText::Tooltip)
    }

    /// Sets the tooltip text.
    pub fn set_tooltip(&self, value: Option<&CharSequence>) -> Result<()> {
        self.set_text(ItemText::Tooltip, sequence(value))
    }

    /// Sets the title from the item's Context resources.
    pub fn set_title_resource(&self, id: u32) -> Result<()> {
        self.set_text(ItemText::Title, resource(id))
    }

    /// Retrieves the submenu of this item, if any.
    pub fn submenu(&self) -> Result<Option<SubMenu>> {
        receive_optional(|present, output| unsafe {
            native_menu_item_sdk_submenu(&self.0, present, output)
        })
        .map(|value| value.map(|menu| SubMenu(Menu(menu))))
    }

    /// Returns the numeric shortcut and normalized modifiers.
    pub fn numeric_shortcut(&self) -> Result<ShortcutKey> {
        receive(|output| unsafe { native_menu_item_sdk_shortcut(&self.0, false, output) })
    }

    /// Returns the alphabetic shortcut and normalized modifiers.
    pub fn alphabetic_shortcut(&self) -> Result<ShortcutKey> {
        receive(|output| unsafe { native_menu_item_sdk_shortcut(&self.0, true, output) })
    }

    /// Sets the numeric shortcut using the given modifiers.
    pub fn set_numeric_shortcut(&self, key: ShortcutKey) -> Result<()> {
        self.set_shortcut(Shortcut::Numeric, key, ShortcutKey::default())
    }

    /// Sets the alphabetic shortcut using the given modifiers.
    pub fn set_alphabetic_shortcut(&self, key: ShortcutKey) -> Result<()> {
        self.set_shortcut(Shortcut::Alphabetic, key, ShortcutKey::default())
    }

    /// Sets the numeric and alphabetic shortcuts together.
    pub fn set_shortcuts(&self, numeric: ShortcutKey, alphabetic: ShortcutKey) -> Result<()> {
        self.set_shortcut(Shortcut::Both, numeric, alphabetic)
    }

    /// Sets only the numeric character, preserving the existing numeric modifiers.
    pub fn set_numeric_shortcut_character(&self, character: u16) -> Result<()> {
        self.set_shortcut(Shortcut::NumericCharacter, ShortcutKey { character, modifiers: 0 }, ShortcutKey::default())
    }

    /// Sets only the alphabetic character, preserving the existing alphabetic modifiers.
    pub fn set_alphabetic_shortcut_character(&self, character: u16) -> Result<()> {
        self.set_shortcut(Shortcut::AlphabeticCharacter, ShortcutKey { character, modifiers: 0 }, ShortcutKey::default())
    }

    /// Sets both characters and preserves the existing modifiers for each shortcut.
    pub fn set_shortcut_characters(&self, numeric: u16, alphabetic: u16) -> Result<()> {
        self.set_shortcut(Shortcut::BothCharacters,
            ShortcutKey { character: numeric, modifiers: 0 }, ShortcutKey { character: alphabetic, modifiers: 0 })
    }

    fn set_shortcut(&self, kind: Shortcut, first: ShortcutKey, second: ShortcutKey) -> Result<()> {
        check(unsafe { native_menu_item_sdk_set_shortcut(&self.0, kind as u32, first, second) })
    }

    /// Returns the original icon, resolving any deferred resource and tint.
    pub fn icon(&self) -> Result<Option<Drawable>> {
        receive_optional(|present, output| unsafe {
            native_menu_item_sdk_icon(&self.0, present, output)
        })
        .map(|value| value.map(Drawable::from_value))
    }

    /// Replaces or clears the original icon.
    pub fn set_icon(&self, icon: Option<&Drawable>) -> Result<()> {
        check(unsafe {
            native_menu_item_sdk_set_icon(&self.0, icon.map(Drawable::as_reference), 0)
        })
    }

    /// Sets an icon resource to be resolved when requested by the presenter.
    pub fn set_icon_resource(&self, resource: u32) -> Result<()> {
        check(unsafe { native_menu_item_sdk_set_icon(&self.0, None, resource) })
    }

    /// Returns the color list used to tint this item's icon.
    pub fn icon_tint(&self) -> Result<Option<ColorStateList>> {
        let tint = receive(|output| unsafe { native_menu_item_sdk_icon_tint(&self.0, output) })?;
        Ok(ptr::NonNull::new(tint).map(|tint| unsafe { ColorStateList::from_native_handle(tint) }))
    }

    /// Sets or clears the color list used to tint this item's icon.
    pub fn set_icon_tint(&self, tint: Option<&ColorStateList>) -> Result<()> {
        let tint = tint.map_or(ptr::null(), ColorStateList::as_native_handle);
        check(unsafe { native_menu_item_sdk_set_icon_tint(&self.0, tint) })
    }

    /// Returns the native value of the original icon tint mode, if supplied.
    pub fn icon_tint_mode(&self) -> Result<Option<i32>> {
        receive_optional(|present, output| unsafe {
            native_menu_item_sdk_icon_tint_mode(&self.0, present, output)
        })
    }

    /// Returns the equivalent original BlendMode native value using the MenuItem default mapping.
    pub fn icon_tint_blend_mode(&self) -> Result<Option<i32>> { self.icon_tint_mode() }

    /// Sets or clears the icon tint using a PorterDuff native value.
    pub fn set_icon_tint_mode(&self, mode: Option<i32>) -> Result<()> {
        check(unsafe {
            native_menu_item_sdk_set_icon_tint_mode(
                &self.0,
                mode.unwrap_or(0),
                mode.is_some(),
                false,
            )
        })
    }

    /// Sets the icon tint for a BlendMode that has a PorterDuff equivalent.
    pub fn set_icon_tint_blend_mode(&self, mode: Option<i32>) -> Result<()> {
        check(unsafe {
            native_menu_item_sdk_set_icon_tint_mode(
                &self.0,
                mode.unwrap_or(0),
                mode.is_some(),
                true,
            )
        })
    }

    /// Sets one of the show-as-action modes and optional flags.
    pub fn set_show_as_action(&self, flags: u32) -> Result<()> {
        self.command(ItemCommand::ShowAsAction, flags as i32)
            .map(|_| ())
    }

    /// Sets the show-as-action flags and returns this same menu item.
    pub fn set_show_as_action_flags(&self, flags: u32) -> Result<&Self> {
        self.set_show_as_action(flags)?;
        Ok(self)
    }

    /// Expands the action view if the presenting menu supports expansion.
    pub fn expand_action_view(&self) -> Result<bool> {
        self.command(ItemCommand::ExpandActionView, 0)
    }

    /// Collapses the action view if it is expanded and the listener accepts it.
    pub fn collapse_action_view(&self) -> Result<bool> {
        self.command(ItemCommand::CollapseActionView, 0)
    }

    /// Returns the same original Intent associated with this item.
    pub fn intent(&self) -> Result<Option<native_intent_sdk::Intent>> {
        receive_optional(|present, output| unsafe {
            native_menu_item_sdk_intent(&self.0, present, output)
        })
        .map(|intent| {
            intent.map(|intent| unsafe { native_intent_sdk::Intent::from_owned_reference(intent) })
        })
    }

    /// Sets the Intent to launch after the earlier click callbacks decline the item.
    pub fn set_intent(&self, intent: Option<&native_intent_sdk::Intent>) -> Result<()> {
        check(unsafe {
            native_menu_item_sdk_set_intent(
                &self.0,
                intent.map(native_intent_sdk::Intent::as_reference),
            )
        })
    }

    /// Returns the original action view created by the item or its provider.
    pub fn action_view(&self) -> Result<Option<ViewResult>> {
        receive_optional(|present, output| unsafe {
            native_menu_item_sdk_action_view(&self.0, present, output)
        })
        .map(|view| view.map(ViewResult::from_owned))
    }

    /// Sets or clears the action view using the same retained UI object.
    pub fn set_action_view(&self, view: Option<&View<'_>>) -> Result<()> {
        check(unsafe {
            native_menu_item_sdk_set_action_view(
                &self.0,
                view.map(|view| view.as_reference()),
                false,
                0,
            )
        })
    }

    /// Inflates the action view from the given layout resource.
    pub fn set_action_view_resource(&self, resource: u32) -> Result<()> {
        check(unsafe { native_menu_item_sdk_set_action_view(&self.0, None, true, resource) })
    }

    /// Installs or clears this item's click listener. It runs before the menu callback.
    pub fn set_on_click<F>(&self, callback: Option<Rc<F>>) -> Result<()>
    where
        F: Fn(&MenuItem) -> Result<bool> + 'static,
    {
        item_click(callback, |descriptor| unsafe {
            native_menu_item_sdk_click(&self.0, descriptor)
        })
    }
}

/// Menu XML inflater bound to its original Context.
#[derive(Clone)]
pub struct MenuInflater(Reference);

impl MenuInflater {
    pub(crate) fn from_owner(reference: Reference) -> Self { Self(reference) }

    /// Adopts the original inflater loan issued to a declaring callback.
    /// # Safety
    /// The reference is a live inflater issued by Framework for this callback.
    pub unsafe fn from_callback_reference(reference: &Reference) -> Self { Self(reference.clone()) }
    /// Creates an inflater for this Context and theme.
    pub fn new(context: &ConstructorContext) -> Result<Self> {
        receive(|output| unsafe { native_menu_inflater_sdk_new(context, None, output) }).map(Self)
    }

    /// Creates an inflater using this Context and the component's declared methods and constructors.
    pub fn with_declarations<T: MenuDeclarations>(
        context: &ConstructorContext,
        owner: Rc<T>,
    ) -> Result<Self> {
        declarations::with_declaration(owner, |declaration| {
            receive(|output| unsafe {
                native_menu_inflater_sdk_new(context, Some(declaration), output)
            })
            .map(Self)
        })
    }

    /// Inflates into the original menu. An absent target fails at the first item insertion.
    pub fn inflate<'a>(&self, resource: u32, menu: impl Into<Option<&'a Menu>>) -> Result<()> {
        let menu = menu.into().map(|menu| &menu.0);
        check(unsafe { native_menu_inflater_sdk_inflate(&self.0, resource, menu) })
    }
}

fn sequence(value: Option<&CharSequence>) -> Titles<'_> {
    Titles {
        sequence: value.map(CharSequence::as_reference),
        resource: 0,
        from_resource: false,
    }
}
fn resource(value: u32) -> Titles<'static> {
    Titles {
        sequence: None,
        resource: value,
        from_resource: true,
    }
}

fn check(failure: *mut c_void) -> Result<()> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

fn receive<T>(call: impl FnOnce(*mut T) -> *mut c_void) -> Result<T> {
    let mut output = MaybeUninit::uninit();
    check(call(output.as_mut_ptr()))?;
    Ok(unsafe { output.assume_init() })
}

fn receive_optional<T>(call: impl FnOnce(*mut bool, *mut T) -> *mut c_void) -> Result<Option<T>> {
    let mut present = false;
    let mut output = MaybeUninit::uninit();
    check(call(&mut present, output.as_mut_ptr()))?;
    Ok(present.then(|| unsafe { output.assume_init() }))
}

fn callback_reference<F>(callback: Rc<F>) -> Reference {
    unsafe {
        Reference::from_raw_parts(
            Rc::into_raw(callback).cast(),
            retain_callback::<F>,
            release_callback::<F>,
        )
    }
}

pub(crate) fn item_click<F>(
    callback: Option<Rc<F>>,
    install: impl FnOnce(Option<&MenuItemClick<'_>>) -> *mut c_void,
) -> Result<()>
where
    F: Fn(&MenuItem) -> Result<bool> + 'static,
{
    let instance = callback.map(callback_reference);
    let descriptor = instance.as_ref().map(|instance| MenuItemClick {
        instance,
        call: item_click_call::<F>,
    });
    check(install(descriptor.as_ref()))
}

// API: M:android.widget.PopupMenu#setOnDismissListener(android.widget.PopupMenu.OnDismissListener), M:android.widget.PopupMenu#setOnMenuItemClickListener(android.widget.PopupMenu.OnMenuItemClickListener), M:android.view.MenuItem#setOnMenuItemClickListener(android.view.MenuItem.OnMenuItemClickListener), M:android.view.View#setOnCreateContextMenuListener(android.view.View.OnCreateContextMenuListener)
unsafe extern "C" fn retain_callback<F>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<F>()) };
}

// API: M:android.widget.PopupMenu#setOnDismissListener(android.widget.PopupMenu.OnDismissListener), M:android.widget.PopupMenu#setOnMenuItemClickListener(android.widget.PopupMenu.OnMenuItemClickListener), M:android.view.MenuItem#setOnMenuItemClickListener(android.view.MenuItem.OnMenuItemClickListener), M:android.view.View#setOnCreateContextMenuListener(android.view.View.OnCreateContextMenuListener)
unsafe extern "C" fn release_callback<F>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<F>()) });
}

// API: M:android.widget.PopupMenu.OnMenuItemClickListener#onMenuItemClick(android.view.MenuItem), M:android.view.MenuItem.OnMenuItemClickListener#onMenuItemClick(android.view.MenuItem)
unsafe extern "C" fn item_click_call<F>(
    data: *const c_void,
    item: &Reference,
    output: *mut bool,
) -> *mut c_void
where
    F: Fn(&MenuItem) -> Result<bool> + 'static,
{
    let callback = unsafe { &*data.cast::<F>() };
    let item = MenuItem(item.clone());
    handle_callback(|| {
        let handled = callback(&item)?;
        unsafe { output.write(handled) };
        Ok(())
    })
}

// API: M:android.widget.PopupMenu.OnDismissListener#onDismiss(android.widget.PopupMenu)
unsafe extern "C" fn dismiss_call<F>(data: *const c_void, popup: &Reference) -> *mut c_void
where
    F: Fn(&PopupMenu) -> Result<()> + 'static,
{
    let callback = unsafe { &*data.cast::<F>() };
    let popup = PopupMenu(popup.clone());
    handle_callback(|| callback(&popup))
}

fn handle_callback(call: impl FnOnce() -> Result<()>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(call))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "menu listener panicked",
            )))
        })
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.view.View.OnCreateContextMenuListener#onCreateContextMenu(android.view.ContextMenu,android.view.View,android.view.ContextMenu.ContextMenuInfo)
unsafe extern "C" fn create_context_menu_call<F>(data: *const c_void, menu: &Reference,
    view: &ViewObjectResult, info: Option<&Reference>,
) -> *mut c_void
where F: Fn(&ContextMenu, &ScopedViewResult<'_>, Option<&ContextMenuInfo>) -> Result<()> + 'static,
{
    handle_callback(|| unsafe {
        let callback = &*data.cast::<F>();
        let menu = ContextMenu::from_callback_reference(menu);
        let info = info.map(|info| ContextMenuInfo::from_callback_reference(info));
        callback(&menu, &ScopedViewResult::borrowed(view), info.as_ref())
    })
}

extern "C" {
    fn native_view_sdk_context_menu_listener(view: &Reference, callback: Option<&CreateContextMenu<'_, ViewObjectResult>>) -> *mut c_void;
    fn native_view_sdk_create_context_menu(view: &Reference, menu: &Reference) -> *mut c_void;
    fn native_view_sdk_show_context_menu(view: &Reference, point: Option<&[f32; 2]>, output: *mut bool) -> *mut c_void;
    fn native_view_group_sdk_show_context_menu_for_child(
        view: &Reference, child: Option<&Reference>, point: Option<&[f32; 2]>, superclass: bool, output: *mut bool,
    ) -> *mut c_void;
    fn native_menu_item_sdk_context_info(item: &Reference, present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_adapter_context_menu_info_sdk_new(view: Option<&Reference>, position: i32, id: i64,
        output: *mut Reference) -> *mut c_void;
    fn native_adapter_context_menu_info_sdk_target(input: &Reference, replace: bool, view: Option<&Reference>,
        present: *mut bool, output: *mut ViewObjectResult) -> *mut c_void;
    fn native_adapter_context_menu_info_sdk_index(input: &Reference, row_id: bool, value: Option<&i64>,
        output: *mut i64) -> *mut c_void;
    fn native_popup_menu_sdk_new(
        context: &ConstructorContext,
        anchor: Option<&Reference>,
        gravity: i32,
        styled: bool,
        style: u32,
        fallback: u32,
        declared: Option<&MenuDeclaration<'_, ConstructorContext>>,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_popup_menu_sdk_menu(input: &Reference, output: *mut Reference) -> *mut c_void;
    fn native_popup_menu_sdk_show(input: &Reference, showing: bool) -> *mut c_void;
    fn native_popup_menu_sdk_gravity(input: &Reference, output: *mut i32) -> *mut c_void;
    fn native_popup_menu_sdk_set_gravity(input: &Reference, gravity: i32) -> *mut c_void;
    fn native_popup_menu_sdk_force_icon(input: &Reference, force: bool) -> *mut c_void;
    fn native_popup_menu_sdk_inflate(input: &Reference, resource: u32) -> *mut c_void;
    fn native_popup_menu_sdk_drag_listener(
        input: &Reference,
        listener: *mut Reference,
        invoke: *mut TouchInvoke,
        source: *mut Reference,
    ) -> *mut c_void;
    fn native_popup_menu_sdk_inflater(input: &Reference, output: *mut Reference) -> *mut c_void;
    fn native_popup_menu_sdk_click(
        input: &Reference,
        callback: Option<&MenuItemClick<'_>>,
    ) -> *mut c_void;
    fn native_popup_menu_sdk_dismiss(
        input: &Reference,
        callback: Option<&PopupDismiss<'_>>,
    ) -> *mut c_void;
    fn native_menu_inflater_sdk_new(
        context: &ConstructorContext,
        declared: Option<&MenuDeclaration<'_, ConstructorContext>>,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_menu_inflater_sdk_inflate(
        input: &Reference,
        resource: u32,
        target: Option<&Reference>,
    ) -> *mut c_void;
    fn native_menu_sdk_add(
        input: &Reference,
        group: i32,
        id: i32,
        order: i32,
        title: Titles<'_>,
        submenu: bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_menu_sdk_item(
        input: &Reference,
        find: bool,
        parent_item: bool,
        value: i32,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_menu_sdk_query(input: &Reference, query: u32, output: *mut i32) -> *mut c_void;
    fn native_menu_sdk_command(
        input: &Reference,
        command: u32,
        id: i32,
        value: bool,
        exclusive: bool,
    ) -> *mut c_void;
    fn native_menu_sdk_action(
        input: &Reference,
        code: i32,
        flags: i32,
        event: *const c_void,
        identifier: bool,
        query: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_menu_item_sdk_query(input: &Reference, query: u32, output: *mut i32) -> *mut c_void;
    fn native_menu_item_sdk_command(
        input: &Reference,
        command: u32,
        value: i32,
        changed: *mut bool,
    ) -> *mut c_void;
    fn native_menu_item_sdk_text(
        input: &Reference,
        field: u32,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_menu_item_sdk_set_text(
        input: &Reference,
        field: u32,
        value: Titles<'_>,
    ) -> *mut c_void;
    fn native_menu_item_sdk_submenu(
        input: &Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_menu_item_sdk_shortcut(
        input: &Reference,
        alphabetic: bool,
        output: *mut ShortcutKey,
    ) -> *mut c_void;
    fn native_menu_item_sdk_set_shortcut(
        input: &Reference,
        kind: u32,
        first: ShortcutKey,
        second: ShortcutKey,
    ) -> *mut c_void;
    fn native_menu_item_sdk_icon(
        input: &Reference,
        present: *mut bool,
        output: *mut DrawableValue,
    ) -> *mut c_void;
    fn native_menu_item_sdk_set_icon(
        input: &Reference,
        icon: Option<&Reference>,
        resource: u32,
    ) -> *mut c_void;
    fn native_menu_item_sdk_action_view(
        input: &Reference,
        present: *mut bool,
        output: *mut crate::object_abi::Object,
    ) -> *mut c_void;
    fn native_menu_item_sdk_set_action_view(
        input: &Reference,
        view: Option<&Reference>,
        has_layout: bool,
        resource: u32,
    ) -> *mut c_void;
    fn native_submenu_sdk_clear_header(input: &Reference) -> *mut c_void;
    fn native_submenu_sdk_header_title(input: &Reference, title: Titles<'_>) -> *mut c_void;
    fn native_submenu_sdk_header_icon(
        input: &Reference,
        icon: Option<&Reference>,
        resource: u32,
        from_resource: bool,
    ) -> *mut c_void;
    fn native_submenu_sdk_header_view(input: &Reference, view: Option<&Reference>) -> *mut c_void;
    fn native_menu_item_sdk_icon_tint(input: &Reference, output: *mut *mut c_void) -> *mut c_void;
    fn native_menu_item_sdk_set_icon_tint(input: &Reference, tint: *const c_void) -> *mut c_void;
    fn native_menu_item_sdk_icon_tint_mode(
        input: &Reference,
        present: *mut bool,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_menu_item_sdk_set_icon_tint_mode(
        input: &Reference,
        mode: i32,
        present: bool,
        blend_mode: bool,
    ) -> *mut c_void;
    fn native_menu_item_sdk_click(
        input: &Reference,
        callback: Option<&MenuItemClick<'_>>,
    ) -> *mut c_void;
    fn native_menu_item_sdk_intent(
        input: &Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_menu_item_sdk_set_intent(
        input: &Reference,
        intent: Option<&Reference>,
    ) -> *mut c_void;
}
