// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow access to the single process VMRuntime compatibility owner.

extern "C" {
    fn native_vm_runtime_get_target_sdk() -> i32;
    fn native_vm_runtime_set_target_sdk(value: i32);
}

/// Original synchronized getter, including unnormalized zero/negative values.
pub fn target_sdk_version() -> i32 {
    unsafe { native_vm_runtime_get_target_sdk() }
}

/// Original synchronized setter; the shared owner also notifies Android libc/linker.
pub fn set_target_sdk_version(value: i32) {
    unsafe { native_vm_runtime_set_target_sdk(value) }
}
