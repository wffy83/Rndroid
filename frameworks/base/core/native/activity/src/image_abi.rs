// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Same-cohort Activity image carriers used by the Framework host and SDK producer.
#![allow(missing_docs)]
use native_application_abi::{image::{Component, Utf8View}, ActivityCallbackArgument,
    ActivityPersistentState, ActivitySavedState, ContextArgument, Reference, ReferenceTransfer};
use native_configuration_client::Configuration;
use native_system_resources_client::{ImageResourcesResult, ImageThemeResult, Theme, XmlParserSdkView};
use std::ffi::c_void;
#[cfg(native_framework_libcore)]
use crate::native_view::object_abi::{ConstructorContext, Object as ViewObjectResult, View};
#[cfg(not(native_framework_libcore))]
use native_view_client::{ConstructorContext, View, ViewObjectResult};
#[cfg(native_framework_libcore)]
use crate::native_toolbar::action_mode::abi::Starting as WindowActionModeStart;
#[cfg(not(native_framework_libcore))]
use native_view_client::action_mode::WindowActionModeStart;

#[repr(C)]
pub struct FactoryRequest {
    pub struct_size: u32,
    pub interface_abi_version: u32,
    pub class_name: Utf8View,
    pub payload: *const u8,
    pub payload_size: u64,
}

#[repr(C)]
pub struct FactoryResult {
    pub struct_size: u32,
    pub base_present: u32,
    pub component: Component,
    pub base: ReferenceTransfer,
    // Borrowed metadata of the actual factory-returned concrete type, not requested name.
    pub actual_class_name: *const u16,
    pub actual_class_name_length: usize,
}

#[repr(C)]
pub struct LifecycleRequest {
    pub struct_size: u32,
    pub operation: u32,
    // Borrowed nullable arguments issued by the original Bundle and PersistableBundle owners.
    // Resident owner operations retain each same object, never a Parcel copy or raw
    // object-layout cast. The two overloads remain distinct when both are null.
    pub state: *const ActivitySavedState,
    pub persistent_state: *const ActivityPersistentState,
    pub persistent_overload: bool,
    // Borrowed lease of this actual derived Activity, not its constructor-only base.
    // An APP capture into an outward/queued original object retains this same lease,
    // so component destruction and image unloading cannot race that real capture.
    pub activity: *const ActivityCallbackArgument,
}

// Null completes the original void lifecycle; non-null transfers one original Runtime failure.
pub type LifecycleDispatch = unsafe extern "C" fn(
    *mut c_void, *const LifecycleRequest,
) -> *mut c_void;

// These are named Activity API callbacks, not a new generic RPC or a Rust value ABI. All
// reference parameters borrow their original SDK object through the synchronous call. An APP
// retains one by its original owner operations, never by reading the pointed-to Rust layout.
pub type ConfigurationChanged = unsafe extern "C" fn(
    *mut c_void, *const Configuration,
) -> *mut c_void;
pub type WindowModeChanged = unsafe extern "C" fn(
    *mut c_void, bool, *const Configuration,
) -> *mut c_void;

/// The real public top-resumed callback, independent of lifecycle persistent overloads.
pub type BooleanCallback = unsafe extern "C" fn(
    *mut c_void, bool,
) -> *mut c_void;

/// Public Activity boolean getters return only the real derived value after success.
pub type BooleanGetter = unsafe extern "C" fn(
    *mut c_void, *mut bool,
) -> *mut c_void;

#[repr(C)]
pub struct ReferenceResult {
    pub struct_size: u32,
    pub present: u32,
    pub reference: ReferenceTransfer,
}
pub type ReferenceGetter = unsafe extern "C" fn(
    *mut c_void, *mut ReferenceResult,
) -> *mut c_void;
pub type ApplyTheme = unsafe extern "C" fn(
    *mut c_void, *const Theme, u32, bool,
) -> *mut c_void;
pub type WindowAttributesChanged = unsafe extern "C" fn(
    *mut c_void, *const native_window_layout_params_sdk::LayoutParams,
) -> *mut c_void;
pub type VoidCallback = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
pub type TitleChanged = unsafe extern "C" fn(
    *mut c_void, *const u16, usize, i32,
) -> *mut c_void;

// Object.toString's reached text consumer. The APP evaluates its actual virtual method and
// synchronously appends that String's UTF16; nullable is a real result, not callback failure.
// No String object/foreign Rust allocation crosses this call or remains borrowed afterward.
pub type ObjectToString = unsafe extern "C" fn(
    *mut c_void, *mut bool, *mut c_void,
    unsafe extern "C" fn(*mut c_void, *const u16, usize),
) -> *mut c_void;

// Context.getTheme is virtual on the actual Activity. The final Resources.Theme result is
// one owned SDK object lease, not the native C++ Theme pointer or a Rust client allocation.
pub type ThemeResult = ImageThemeResult;
pub type GetTheme = unsafe extern "C" fn(
    *mut c_void, *mut ThemeResult,
) -> *mut c_void;

// Context.getResources is another real virtual method of this same Activity object. Its
// result retains the original Resources owner (including Resources.mSystem), never a
// serialized configuration or a client-created substitute Resources allocation.
pub type ResourcesResult = ImageResourcesResult;
pub type GetResources = unsafe extern "C" fn(
    *mut c_void, *mut ResourcesResult,
) -> *mut c_void;

#[repr(C)]
pub struct ViewResult {
    pub struct_size: u32,
    pub present: u32,
    // Nullable owned SDK View lease. A failed callback may already have produced this lease;
    // it is released before returning the original failure, while the image is still rooted.
    pub view: ReferenceTransfer,
}

// AttributeSet is this same XmlBlock Parser's paired SDK view, synchronously
// borrowed. Escaping APP consumers clone its object lease and retain the same
// Cursor handle; no object.data interpretation or parser snapshot is valid.
pub type CreateView = unsafe extern "C" fn(
    *mut c_void, *const View<'_>,
    *const u16, usize, *const ConstructorContext,
    *const XmlParserSdkView, *mut ViewResult,
) -> *mut c_void;

/// The distinct original three-argument virtual overload. Factory2's superclass calls
/// this override for a non-fragment name; a four-argument slot is not its replacement.
pub type CreateViewLegacy = unsafe extern "C" fn(
    *mut c_void, *const u16, usize, *const ContextArgument,
    *const XmlParserSdkView, *mut ViewResult,
) -> *mut c_void;

/// Actual protected virtual attachBaseContext with its original nullable Context.
pub type AttachBaseContext = unsafe extern "C" fn(
    *mut c_void, *const ContextArgument,
) -> *mut c_void;

pub type PanelContent = unsafe extern "C" fn(*mut c_void, bool, i32, Option<&ViewObjectResult>,
    &Reference, *mut bool) -> *mut c_void;
pub type OptionsMenu = unsafe extern "C" fn(*mut c_void, bool, &Reference, *mut bool) -> *mut c_void;
pub type CreatePanelView = unsafe extern "C" fn(*mut c_void, i32, *mut ViewResult) -> *mut c_void;
pub type OptionsItem = unsafe extern "C" fn(*mut c_void, &Reference, *mut bool) -> *mut c_void;
pub type ActionModeStarted = unsafe extern "C" fn(*mut c_void, &Reference, &Reference) -> *mut c_void;
pub type ActionModeFinished = unsafe extern "C" fn(*mut c_void, &Reference) -> *mut c_void;
pub type ActionModeStarting = unsafe extern "C" fn(*mut c_void, &WindowActionModeStart<'_>, &mut bool,
    *mut Reference) -> *mut c_void;
pub type CreateContextMenu = unsafe extern "C" fn(*mut c_void, &Reference, &ViewObjectResult, Option<&Reference>) -> *mut c_void;

#[repr(C)]
pub struct ResolvedMenuClick {
    pub index: usize,
    pub needs_activity: bool,
}
pub type LookupMenuClick = unsafe extern "C" fn(*const u16, usize, *mut bool, *mut ResolvedMenuClick) -> *mut c_void;
pub type InvokeMenuClick = unsafe extern "C" fn(*const c_void, usize, &Reference, *mut bool) -> *mut c_void;
pub type ConstructMenuClass<Context> = unsafe extern "C" fn(
    *const u16, usize, &Context, *mut bool, *mut Reference,
) -> *mut c_void;

#[repr(C)]
pub struct MenuOperations<Context> {
    pub lookup_click: Option<LookupMenuClick>,
    pub invoke_click: Option<InvokeMenuClick>,
    pub construct_view: Option<ConstructMenuClass<Context>>,
    pub construct_provider: Option<ConstructMenuClass<Context>>,
}

impl<Context> Copy for MenuOperations<Context> {}
impl<Context> Clone for MenuOperations<Context> {
    fn clone(&self) -> Self { *self }
}

impl<Context> MenuOperations<Context> {
    #[cfg(native_framework_libcore)]
    pub(crate) fn is_empty(&self) -> bool {
        self.lookup_click.is_none() && self.construct_view.is_none() && self.construct_provider.is_none()
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Operations {
    pub struct_size: u32,
    pub reserved: u32,
    pub domain: u64,
    pub dispatch: Option<LifecycleDispatch>,
    pub on_configuration_changed: Option<ConfigurationChanged>,
    pub on_picture_in_picture_mode_changed: Option<WindowModeChanged>,
    pub on_multi_window_mode_changed: Option<WindowModeChanged>,
    pub on_apply_theme_resource: Option<ApplyTheme>,
    pub on_window_attributes_changed: Option<WindowAttributesChanged>,
    pub on_create_view: Option<CreateView>,
    pub object_to_string: Option<ObjectToString>,
    pub get_theme: Option<GetTheme>,
    pub get_resources: Option<GetResources>,
    pub on_create_view_legacy: Option<CreateViewLegacy>,
    pub attach_base_context: Option<AttachBaseContext>,
    pub on_title_changed: Option<TitleChanged>,
    pub on_top_resumed_activity_changed: Option<BooleanCallback>,
    pub is_finishing: Option<BooleanGetter>,
    pub is_destroyed: Option<BooleanGetter>,
    pub on_content_changed: Option<VoidCallback>,
    pub get_window_manager: Option<ReferenceGetter>,
    pub get_base_context: Option<ReferenceGetter>,
    pub on_create_description: Option<ReferenceGetter>,
    pub get_window: Option<ReferenceGetter>,
    pub on_window_focus_changed: Option<BooleanCallback>,
    pub panel_content: Option<PanelContent>,
    pub options_item: Option<OptionsItem>,
    pub on_navigate_up: Option<BooleanGetter>,
    // Immutable finite class metadata of THIS loaded image. A missing slot
    // means no migrated declared constructor, never a Factory2 success/null.
    pub create_declared_view: Option<DeclaredViewConstructor>,
    pub create_declared_fragment: Option<DeclaredFragmentConstructor>,
    pub inflation:Option<super::inflation_abi::Issue>,
    pub dispatch_touch_event: Option<unsafe extern "C" fn(*mut c_void, *const c_void, *mut bool) -> *mut c_void>,
    pub on_touch_event: Option<unsafe extern "C" fn(*mut c_void, *const c_void, *mut bool) -> *mut c_void>,
    pub on_user_interaction: Option<VoidCallback>,
    pub finish: Option<VoidCallback>,
    pub on_trim_memory: Option<unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void>,
    pub dispatch_key_event: Option<InputCallback>,
    pub dispatch_key_shortcut_event: Option<InputCallback>,
    pub on_key_shortcut: Option<KeyShortcut>,
    pub on_key_down: Option<InputCallback>,
    pub on_key_up: Option<InputCallback>,
    pub on_back_pressed: Option<VoidCallback>,
    pub on_new_intent: Option<unsafe extern "C" fn(*mut c_void, *const Reference) -> *mut c_void>,
    pub retain_non_configuration_instance: Option<ReferenceGetter>,
    pub action_mode_started: Option<ActionModeStarted>,
    pub action_mode_finished: Option<ActionModeFinished>,
    pub create_context_menu: Option<CreateContextMenu>,
    pub context_item: Option<OptionsItem>,
    pub menu_closed: Option<unsafe extern "C" fn(*mut c_void, bool, Option<&Reference>) -> *mut c_void>,
    pub panel_menu: Option<unsafe extern "C" fn(*mut c_void, bool, i32, Option<&Reference>, *mut bool) -> *mut c_void>,
    pub create_panel_view: Option<CreatePanelView>,
    pub options_menu: Option<OptionsMenu>,
    pub menu: MenuOperations<ConstructorContext>,
    pub action_mode_starting: Option<ActionModeStarting>,
}

// Pair the exact callback table length with activitythread/native_app_image.h.
const _: () = assert!(std::mem::size_of::<Operations>() == 16 + 54 * std::mem::size_of::<usize>());

#[repr(u32)]
pub(crate) enum MenuCallback {
    Opened = 0,
    PanelClosed = 1,
    OptionsClosed = 2,
    ContextClosed = 3,
    CreateFragmentOptions = 4,
    PrepareFragmentOptions = 5,
    CreateParentOptions = 6,
    PrepareParentOptions = 7,
    ParentOptionsItem = 8,
    ParentContextItem = 9,
}

#[repr(u32)]
pub(crate) enum OptionsMenuOperation {
    Open = 0,
    Close = 1,
    Invalidate = 2,
}

impl TryFrom<u32> for OptionsMenuOperation {
    type Error = native_handler_runtime::CallbackFailure;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Open),
            1 => Ok(Self::Close),
            2 => Ok(Self::Invalidate),
            _ => Err(native_throwable_sdk::illegal_argument_message(None)),
        }
    }
}

pub type InputCallback = unsafe extern "C" fn(*mut c_void, *const c_void, *mut bool) -> *mut c_void;
pub type KeyShortcut = unsafe extern "C" fn(*mut c_void, i32, *const c_void, *mut bool) -> *mut c_void;

pub type DeclaredFragmentConstructor = unsafe extern "C" fn(
    *mut c_void,*const u16,usize,*const ConstructorContext,
    *mut ViewResult)->*mut c_void;

pub type DeclaredViewConstructor = unsafe extern "C" fn(
    *mut c_void, *const u16, usize,
    *const ConstructorContext,
    *const XmlParserSdkView,
    *mut ViewResult) -> *mut c_void;
