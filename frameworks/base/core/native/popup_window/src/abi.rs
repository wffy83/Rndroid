// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/PopupWindow.java
// Copyright (C) 2007 The Android Open Source Project

//! Public PopupWindow callback descriptor, shared with its safe SDK.
use native_application_abi::Reference;
use std::ffi::c_void;

#[repr(C)]
#[derive(Clone)]
pub struct OnDismiss {
    pub receiver: Reference,
    pub invoke: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}

#[repr(u32)]
pub(super) enum Property {
    Width = 0,
    Height = 1,
    Focusable = 2,
    Touchable = 3,
    OutsideTouchable = 4,
    Clipping = 5,
    ClipToScreen = 6,
    InScreen = 7,
    AttachedInDecor = 8,
    TouchModal = 9,
    OverlapAnchor = 10,
    InputMethodMode = 11,
    SoftInputMode = 12,
    AnimationStyle = 13,
    WindowType = 14,
    Elevation = 15,
    SplitTouch = 16,
}

impl Property {
    #[allow(dead_code)] // The SDK consumer only encodes these values.
    pub(super) fn from_raw(id: u32) -> Option<Self> {
        Some(match id {
            0 => Self::Width,
            1 => Self::Height,
            2 => Self::Focusable,
            3 => Self::Touchable,
            4 => Self::OutsideTouchable,
            5 => Self::Clipping,
            6 => Self::ClipToScreen,
            7 => Self::InScreen,
            8 => Self::AttachedInDecor,
            9 => Self::TouchModal,
            10 => Self::OverlapAnchor,
            11 => Self::InputMethodMode,
            12 => Self::SoftInputMode,
            13 => Self::AnimationStyle,
            14 => Self::WindowType,
            15 => Self::Elevation,
            16 => Self::SplitTouch,
            _ => return None,
        })
    }
}
