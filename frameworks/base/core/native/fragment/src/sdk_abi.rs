// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Fragment.java
// Copyright (C) 2010 The Android Open Source Project

//! Fragment's finite declaring callbacks; no APP Rust layout crosses Frame.
use native_application_abi::{LocalFieldValue,Reference,SharedReference};
#[cfg(native_framework_libcore)]
pub(super) use crate::native_view::object_abi::View;
#[cfg(not(native_framework_libcore))]
use native_view_client::View;
use std::ffi::c_void;
/// The same original Fragment, owning its current outward field root.
#[repr(transparent)]
#[derive(Clone)]
pub struct Fragment(pub(super) Reference);

/// Constructor-issued inward Fragment member, never an outward Activity root.
#[repr(C)]
#[derive(Clone)]
pub struct Source{
    /// Resident same-Fragment inward member metadata.
    pub(super) object:SharedReference,
    /// Acquires the same Fragment's outward source, returning owned CF or null.
    pub(super) root:unsafe extern "C" fn(*const c_void,*mut Fragment)->*mut c_void,
}
/// Original lifecycle override borrowing its actual Fragment and argument references.
pub type Lifecycle=unsafe extern "C" fn(*const c_void,&Fragment,*const Reference)->*mut c_void;
/// Original onCreateView override with nullable View result and owned failure output.
pub type CreateView=unsafe extern "C" fn(*const c_void,&Fragment,
    &native_layout_inflater_client::LayoutInflaterLease,
    Option<&View<'_>>,*const Reference,*mut bool,*mut View<'static>)->*mut c_void;
/// Original onViewCreated with the actual inserted View and optional saved state.
pub type ViewCreated = unsafe extern "C" fn(*const c_void, &Fragment, &View<'_>,
    *const Reference) -> *mut c_void;
/// Original onTrimMemory on the same declared Fragment instance.
pub type TrimMemory = unsafe extern "C" fn(*const c_void, &Fragment, i32) -> *mut c_void;
/// Original onCreateOptionsMenu with its two active SDK arguments.
pub type CreateOptionsMenu = unsafe extern "C" fn(*const c_void, &Fragment, &Reference, &Reference) -> *mut c_void;
/// Original preparation with the same non-null Menu loan.
pub type PrepareOptionsMenu = unsafe extern "C" fn(*const c_void, &Fragment, &Reference) -> *mut c_void;
/// Original close notification, including the custom panel's nullable Menu.
pub type OptionsMenuClosed = unsafe extern "C" fn(*const c_void, &Fragment, Option<&Reference>) -> *mut c_void;
/// Original menu item callback and its boolean consumption result.
pub type MenuItemSelected = unsafe extern "C" fn(*const c_void, &Fragment, &Reference, *mut bool) -> *mut c_void;
/// Original onDestroyOptionsMenu notification.
pub type DestroyOptionsMenu = unsafe extern "C" fn(*const c_void, &Fragment) -> *mut c_void;
/// Original onHiddenChanged notification.
pub type HiddenChanged = unsafe extern "C" fn(*const c_void, &Fragment, bool) -> *mut c_void;
/// Cohort version of the Fragment declaring callback table.
pub const DECLARATION_VERSION: u32 = 7;
/// Constructor-issued actual Fragment declaration and its original MAIN capability.
#[repr(C)]
pub struct Declaration{
    /// Byte size of this paired same-cohort declaration layout.
    pub struct_size:u32,
    /// Version shared by its actual constructor and readers.
    pub version:u32,
    /// Original MAIN allocation and its live captured-field capability.
    pub local:LocalFieldValue,
    /// Borrowed UTF-16 binary name of the actual declaring Fragment class.
    pub class_name:*const u16,
    /// Number of units in that declaration-name span.
    pub class_name_length:usize,
    /// Actual onCreate override, or inherited body when absent.
    pub on_create:Option<Lifecycle>,
    /// Actual onResume override.
    pub on_resume:Option<Lifecycle>,
    /// Actual onPause override.
    pub on_pause:Option<Lifecycle>,
    /// Actual onDestroy override.
    pub on_destroy:Option<Lifecycle>,
    /// Actual onCreateView override with its original nullable result.
    pub on_create_view:Option<CreateView>,
    /// Original onViewCreated and onDestroyView on the same declaring object.
    pub on_view_created: Option<ViewCreated>,
    /// Original onDestroyView override.
    pub on_destroy_view: Option<Lifecycle>,
    /// Actual ComponentCallbacks2 override, absent for inherited Fragment body.
    pub on_trim_memory:Option<TrimMemory>,
    /// Actual onCreateOptionsMenu override.
    pub on_create_options_menu: Option<CreateOptionsMenu>,
    /// Actual onPrepareOptionsMenu override.
    pub on_prepare_options_menu: Option<PrepareOptionsMenu>,
    /// Actual onOptionsMenuClosed override.
    pub on_options_menu_closed: Option<OptionsMenuClosed>,
    /// Actual onDestroyOptionsMenu override.
    pub on_destroy_options_menu: Option<DestroyOptionsMenu>,
    /// Actual onOptionsItemSelected override.
    pub on_options_item_selected: Option<MenuItemSelected>,
    /// Actual onContextItemSelected override.
    pub on_context_item_selected: Option<MenuItemSelected>,
    /// Actual onHiddenChanged override.
    pub on_hidden_changed: Option<HiddenChanged>,
}
