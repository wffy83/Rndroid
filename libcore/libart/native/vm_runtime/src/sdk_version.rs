// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VMRuntime.SdkVersionContainer's one lazy process-wide field in core-libart.
use once_cell::sync::Lazy;

extern "C" { fn native_vm_runtime_sdk_version_read() -> i32; }
static SDK_VERSION: Lazy<i32> = Lazy::new(|| unsafe { native_vm_runtime_sdk_version_read() });

/// VMRuntime.getSdkVersion(), NOT its separately synchronized targetSdkVersion field.
pub fn sdk_version() -> i32 { *SDK_VERSION }
