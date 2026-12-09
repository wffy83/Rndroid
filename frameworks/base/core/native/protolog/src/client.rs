// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Narrow client of the one process-shared ProtoLogImpl owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_protolog_client;

#[cfg(native_framework_libcore)]
use crate::native_protolog_owner::native_protolog_wm_debug_anim_enabled;
extern "C" {
    #[cfg(not(native_framework_libcore))] fn native_protolog_wm_debug_anim_enabled() -> bool;
    fn native_protolog_sdk_set_require_tool(required: bool);
}

/// Calls ProtoLogImpl.isEnabled(WM_DEBUG_ANIM), including its first-access
/// singleton initialization. It is not a cached or compile-time false value.
pub fn wm_debug_anim_enabled() -> bool {
    #[cfg(native_framework_libcore)]
    { native_protolog_wm_debug_anim_enabled() }
    #[cfg(not(native_framework_libcore))]
    unsafe { native_protolog_wm_debug_anim_enabled() }
}

/// Original direct common.ProtoLog field write, issued by SystemUIApplication.
pub fn set_require_protolog_tool(required: bool) {
    unsafe { native_protolog_sdk_set_require_tool(required); }
}
