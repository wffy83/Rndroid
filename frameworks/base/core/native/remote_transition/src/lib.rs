// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/RemoteTransition.java
// Copyright (C) 2021 The Android Open Source Project

//! Original RemoteTransition, TransitionFilter and Requirement cold API values.
//! Each is one canonical Frame allocation; no Shell endpoint or matcher state
//! is synthesized by construction. Actual fields retain their original objects.

#[cfg(not(native_framework_libcore))]
extern crate self as native_remote_transition;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;

use binder::SpIBinder;
use crate::native_intent::component_reference::ComponentReference;
use std::sync::{Arc,Mutex};
mod parcel;
mod sdk;
pub use sdk::{retain_remote_transition, retain_transition_filter};
mod stub_sdk;
/// Original remote endpoint, calling application and nullable debug-name value.
pub struct RemoteTransition{
    /// Same original IRemoteTransition endpoint, still logical until a native boundary.
    pub remote:RemoteEndpoint,
    /// Original nullable calling application-thread Binder.
    pub app_thread:Option<SpIBinder>,
    /// Original nullable UTF-16 debug name.
    pub debug_name:Option<Vec<u16>>,
}
/// Original IRemoteTransition reference without eager logical-peer publication.
pub enum RemoteEndpoint{
    /// Same already materialized native Binder.
    Native(SpIBinder),
    /// Same constructor-issued logical Binder holder.
    Logical(native_application_abi::SharedReference),
}
/// Original TransitionFilter fields; construction does not register a Shell matcher.
#[derive(Default)]
pub struct TransitionFilter{
    /// Nullable original transition-type array; null imposes no type restriction.
    pub type_set:Option<Arc<Vec<i32>>>,
    /// All these original flags must be set on a matching transition.
    pub flags:i32,
    /// All these original flags must not be set on a matching transition.
    pub not_flags:i32,
    /// Nullable original requirement array, retaining its same nullable elements.
    pub requirements:Option<Arc<Vec<Option<Arc<Mutex<Requirement>>>>>>,
}
/// Original TransitionFilter.Requirement fields and their constructor defaults.
pub struct Requirement{
    /// Required original activity type, initially ACTIVITY_TYPE_UNDEFINED.
    pub activity_type:i32,
    /// Whether a change must be independent of its parents, initially true.
    pub must_be_independent:bool,
    /// Whether a match makes the parent filter fail.
    pub not:bool,
    /// Nullable original transition-mode array.
    pub modes:Option<Arc<Vec<i32>>>,
    /// All these original flags must be set on the change.
    pub flags:i32,
    /// Whether the matched change must be a task.
    pub must_be_task:bool,
    /// Original container z-order requirement, initially CONTAINER_ORDER_ANY.
    pub order:i32,
    /// Same nullable canonical top-activity ComponentName.
    pub top_activity:Option<ComponentReference>,
}
impl Default for Requirement{
    fn default()->Self{Self{activity_type:0,must_be_independent:true,not:false,modes:None,flags:0,
        must_be_task:false,order:0,top_activity:None}}
}
