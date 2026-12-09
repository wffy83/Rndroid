// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/VintfRuntimeInfo.java
//   Copyright (C) 2017 The Android Open Source Project
// frameworks/base/core/jni/android_os_VintfRuntimeInfo.cpp
//   Copyright (C) 2017 The Android Open Source Project

//! Complete core/java/android/os/VintfRuntimeInfo.java. Every getter fetches the
//! original flag set from shared libvintf; no RuntimeInfo/default/cache lives here.
//! Holding table: C++ RuntimeInfo shared_ptr / synchronous external snapshot /
//! original field read and String conversion / native return; returned String /
//! canonical Core value / caller retention / final caller Drop. Native fetch
//! failure remains the original null/zero, separate from a String allocation CF.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_build_time_owner::vintf_common as io;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
extern "C" {
    fn native_vintf_runtime_kernel_sepolicy() -> i64;
    fn native_vintf_runtime_cpu_info(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_runtime_os_name(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_runtime_node_name(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_runtime_os_release(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_runtime_os_version(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_runtime_hardware_id(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_runtime_kernel_version(
        context: *mut c_void,
        receive: io::Receive,
    ) -> *mut c_void;
    fn native_vintf_runtime_boot_avb(context: *mut c_void, receive: io::Receive) -> *mut c_void;
    fn native_vintf_runtime_boot_vbmeta_avb(
        context: *mut c_void,
        receive: io::Receive,
    ) -> *mut c_void;
}
/// Original static facade with its private, unavailable constructor.
pub struct VintfRuntimeInfo {
    _private: (),
}
impl VintfRuntimeInfo {
    /// Original POLICYVERS fetch; zero on failure, otherwise its jlong value.
    pub fn kernel_sepolicy_version() -> i64 {
        unsafe { native_vintf_runtime_kernel_sepolicy() }
    }
    /// Original CPU_INFO fetch and complete /proc/cpuinfo content.
    pub fn cpu_info() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_cpu_info)
    }
    /// Original CPU_VERSION osName.
    pub fn os_name() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_os_name)
    }
    /// Original CPU_VERSION nodeName.
    pub fn node_name() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_node_name)
    }
    /// Original CPU_VERSION osRelease.
    pub fn os_release() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_os_release)
    }
    /// Original CPU_VERSION osVersion.
    pub fn os_version() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_os_version)
    }
    /// Original CPU_VERSION hardwareId.
    pub fn hardware_id() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_hardware_id)
    }
    /// Original CPU_VERSION parsed kernel version's libvintf formatting.
    pub fn kernel_version() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_kernel_version)
    }
    /// Original AVB bootAvbVersion, or null on its shared fetch failure.
    pub fn boot_avb_version() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_boot_avb)
    }
    /// Original AVB bootVbmetaAvbVersion, or null on its shared fetch failure.
    pub fn boot_vbmeta_avb_version() -> Result<Option<SharedUtf16>, CallbackFailure> {
        io::text(native_vintf_runtime_boot_vbmeta_avb)
    }
}
