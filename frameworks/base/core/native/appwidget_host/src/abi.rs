// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/appwidget/AppWidgetHost.java
// Copyright (C) 2009 The Android Open Source Project

//! Constructor-issued metadata of this one original AppWidgetHost subclass.
//! Not a callback registry, Context substitute or new Android API.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone)]
/// Original subclass operations and independent declaring-image lifetime.
pub struct Operations{
    /// Size in bytes of this constructor-issued operations structure.
    pub struct_size:u32,
    /// Version of this same constructor metadata layout.
    pub revision:u32,
    /// Selected implementations are resident Arc fields; these operations may
    /// retain/release on Binder, MAIN and UI_HELPER without touching an APP Rc.
    pub instance:SharedReference,
    /// Promote the same original enclosing source into one owned output, or transfer its CF.
    pub root_source:unsafe extern "C" fn(*const c_void,*mut Reference)->*mut c_void,
    /// Invoke the original subclass providers-changed callback on the same instance.
    pub providers_changed:unsafe extern "C" fn(*const c_void)->*mut c_void,
    /// Invoke the original subclass removal callback with the actual widget id.
    pub app_widget_removed:unsafe extern "C" fn(*const c_void,i32)->*mut c_void,
    /// Optional original provider-changed override; absence selects the original base body.
    pub provider_changed:Option<unsafe extern "C" fn(*const c_void,*const Member,i32,*const Reference)->*mut c_void>,
}
#[repr(C)]
#[derive(Clone)]
/// Same AppWidgetHost member identity and its constructor-issued outward projection.
pub struct Member{
    /// Owned original Host reference, not an outward Activity/Application source.
    pub object:SharedReference,
    /// Root this same Host and its original enclosing graph for one outward API loan.
    pub root:unsafe extern "C" fn(*const Reference,*mut Reference)->*mut c_void,
}
/// Actual nullable RemoteViews.InteractionHandler object. Invocation is not
/// admitted by this selected no-HostView startup group; identity/holding is.
#[repr(C)]
#[derive(Clone)]
pub struct InteractionHandler{
    /// Same original interaction-handler object retained by the Host field.
    pub(super) object: native_application_abi::SharedReference,
}
