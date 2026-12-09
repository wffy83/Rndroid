// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Menu.java
// Copyright (C) 2006 The Android Open Source Project

//! Packet layouts shared by the public Menu, MenuItem and PopupMenu SDK.
use native_application_abi::Reference;
use std::ffi::c_void;

macro_rules! selector {
    ($name:ident { $($variant:ident = $value:literal,)* }) => {
        #[repr(u32)]
        #[derive(Clone, Copy)]
        pub enum $name { $($variant = $value,)* }

        impl TryFrom<u32> for $name {
            type Error = ();

            fn try_from(value: u32) -> Result<Self, Self::Error> {
                match value {
                    $($value => Ok(Self::$variant),)*
                    _ => Err(()),
                }
            }
        }
    };
}

selector! { MenuCommand {
    Clear = 0,
    Close = 1,
    RemoveItem = 2,
    RemoveGroup = 3,
    GroupCheckable = 4,
    GroupVisible = 5,
    GroupEnabled = 6,
    GroupDivider = 7,
    Qwerty = 8,
}}

selector! { MenuQuery {
    Size = 0,
    HasVisibleItems = 1,
}}

selector! { ItemQuery {
    Id = 0,
    Group = 1,
    Order = 2,
    Visible = 3,
    Enabled = 4,
    Checkable = 5,
    Checked = 6,
    ActionViewExpanded = 7,
    HasSubMenu = 8,
}}

selector! { ItemCommand {
    Visible = 0,
    Enabled = 1,
    Checkable = 2,
    Checked = 3,
    ShowAsAction = 4,
    ExpandActionView = 5,
    CollapseActionView = 6,
}}

selector! { ItemText {
    Title = 0,
    CondensedTitle = 1,
    ContentDescription = 2,
    Tooltip = 3,
}}

selector! { Shortcut {
    Numeric = 0,
    Alphabetic = 1,
    Both = 2,
    NumericCharacter = 3,
    AlphabeticCharacter = 4,
    BothCharacters = 5,
}}

/// A menu shortcut's UTF-16 code unit and Android KeyEvent modifier bits.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ShortcutKey {
    /// Key character stored for this item.
    pub character: u16,
    /// Normalized KeyEvent modifier mask.
    pub modifiers: i32,
}

#[repr(C)]
pub struct Titles<'a> {
    pub sequence: Option<&'a Reference>,
    pub resource: u32,
    pub from_resource: bool,
}

/// Invokes the original listener with the current MenuItem on its owner.
pub type ItemInvoke = unsafe extern "C" fn(*const c_void, &Reference, *mut bool) -> *mut c_void;

#[repr(C)]
pub struct MenuItemClick<'a> {
    pub instance: &'a Reference,
    pub call: ItemInvoke,
}

#[repr(C)]
pub(crate) struct CreateContextMenu<'a, V> {
    pub instance: &'a Reference,
    pub call: unsafe extern "C" fn(
        *const c_void, &Reference, &V, Option<&Reference>,
    ) -> *mut c_void,
}

#[repr(C)]
pub struct PopupDismiss<'a> {
    pub instance: &'a Reference,
    pub call: unsafe extern "C" fn(*const c_void, &Reference) -> *mut c_void,
}

#[repr(C)]
pub struct ActionExpand<'a> {
    pub instance: &'a Reference,
    pub expand: ItemInvoke,
    pub collapse: ItemInvoke,
}

selector! { ProviderQuery {
    OverridesVisibility = 0,
    IsVisible = 1,
    HasSubMenu = 2,
    PerformDefaultAction = 3,
}}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ActionProviderCalls {
    pub query: unsafe extern "C" fn(*const c_void, u32, *mut bool) -> *mut c_void,
    pub action_view: unsafe extern "C" fn(
        *const c_void,
        Option<&Reference>,
        *mut bool,
        *mut Reference,
    ) -> *mut c_void,
    pub prepare_submenu: unsafe extern "C" fn(*const c_void, &Reference) -> *mut c_void,
}

#[repr(C)]
pub struct ActionProviderDeclaration<'a> {
    pub instance: &'a Reference,
    pub calls: ActionProviderCalls,
}

#[repr(C)]
pub struct ActionVisibility<'a> {
    pub instance: &'a Reference,
    pub changed: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
}

/// Resolves the XML method name to an owned listener and its invocation callback.
pub type ResolveClick = unsafe extern "C" fn(
    *const c_void,
    *const u16,
    usize,
    *mut bool,
    *mut Reference,
    *mut ItemInvoke,
) -> *mut c_void;
/// Constructs a named action View or ActionProvider using the inflater's Context.
pub type ResolveFactory<Context> = unsafe extern "C" fn(
    *const c_void,
    *const u16,
    usize,
    &Context,
    *mut bool,
    *mut Reference,
) -> *mut c_void;

#[repr(C)]
pub struct MenuDeclarationCalls<Context> {
    pub click: ResolveClick,
    pub view: ResolveFactory<Context>,
    pub provider: ResolveFactory<Context>,
}

impl<Context> Copy for MenuDeclarationCalls<Context> {}
impl<Context> Clone for MenuDeclarationCalls<Context> {
    fn clone(&self) -> Self { *self }
}

#[repr(C)]
pub struct MenuDeclaration<'a, Context> {
    pub instance: &'a Reference,
    pub calls: MenuDeclarationCalls<Context>,
}
