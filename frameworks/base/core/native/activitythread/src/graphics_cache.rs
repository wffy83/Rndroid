// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread.setupGraphicsSupport's HardwareRenderer disk-cache path.
//! Driver-selection/GraphicsEnvironment and RenderScript initialization remain separate
//! unfinished paths; this is not a successful stand-in for their whole initialization.
#[cfg(native_framework_libcore)]
use crate::native_process_uid;
use super::{ActivityThreadStartupError, ActivityThreadDispatcher};

impl ActivityThreadDispatcher {
    pub(super) fn initialize_bound_hardware_renderer_cache(&self)
        -> Result<(), ActivityThreadStartupError> {
        // Original isolated branch is selected by the caller. System package has no data dirs.
        if self.application_context.package_name() == "android" { return Ok(()); }
        let _policy = crate::native_strictmode_runtime::NativeStrictMode::allow_thread_disk_writes_mask();
        let device_context = self.application_context.create_device_protected_storage_context();
        // Preserve both getters and their mkdir/mode/gid/xattr/error effects, in original order.
        let _code_cache = device_context.get_code_cache_dir()?;
        let cache = device_context.get_cache_dir()?;
        let manager = crate::native_activity_thread_package_manager::get_package_manager()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // This is raw ActivityThread IPackageManager, not ApplicationPackageManager's UID cache.
        let packages = crate::native_package_client::NativePackageClient::package_names_for_uid_on_binder(
            manager, native_process_uid::my_uid() as i32).map_err(|status| {
                let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                native_binder_death::failure::status_to_callback_failure(status)
            })?;
        if packages.is_some() {
            crate::native_hardware_renderer::HardwareRenderer::setup_disk_cache(&cache)?;
        }
        Ok(())
    }
}
