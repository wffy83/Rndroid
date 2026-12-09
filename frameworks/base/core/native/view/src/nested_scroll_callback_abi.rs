// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Loans used by the existing View declaration transport for ViewParent callbacks.

use super::object_abi::{Object, View};
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) enum Action<Child> {
    Start { child: Child, axes: i32 },
    Accepted { child: Child, axes: i32 },
    Stop,
    Scroll { consumed: [i32; 2], unconsumed: [i32; 2] },
    PreScroll { delta: [i32; 2] },
    Fling { velocity: [f32; 2], consumed: bool },
    PreFling { velocity: [f32; 2] },
}

impl<Child: Copy> Action<Child> {
    pub(super) fn child(self) -> Option<Child> {
        match self {
            Self::Start { child, .. } | Self::Accepted { child, .. } => Some(child),
            _ => None,
        }
    }

    pub(super) fn with_child<T>(self, child: impl FnOnce(Child) -> T) -> Action<T> {
        match self {
            Self::Start { child: value, axes } => Action::Start { child: child(value), axes },
            Self::Accepted { child: value, axes } => Action::Accepted { child: child(value), axes },
            Self::Stop => Action::Stop,
            Self::Scroll { consumed, unconsumed } => Action::Scroll { consumed, unconsumed },
            Self::PreScroll { delta } => Action::PreScroll { delta },
            Self::Fling { velocity, consumed } => Action::Fling { velocity, consumed },
            Self::PreFling { velocity } => Action::PreFling { velocity },
        }
    }
}

#[repr(C)]
pub(super) struct SuperCall {
    pub(super) data: *const c_void,
    pub(super) invoke: unsafe extern "C" fn(*const c_void, *mut [i32; 2], *mut bool) -> *mut c_void,
}

pub(super) type ParentCallback = unsafe extern "C" fn(
    *const c_void, &View<'_>, &Object, &Action<&Object>, *mut [i32; 2], &SuperCall, *mut bool,
) -> *mut c_void;
