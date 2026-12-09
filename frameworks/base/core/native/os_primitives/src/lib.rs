// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.os primitive and native-handle source units.
pub mod outcome_receiver;
pub mod update_engine_callback;

pub mod i_interface;
pub mod bugreport_params;
pub mod carrier_associated_app_entry;
pub mod cpu_usage_info;
mod value_support;
pub mod native_handle;
pub mod hidl_memory;

#[cfg(native_framework_libcore)]
pub(crate) use crate::native_block_guard::ThreadPolicyScope;

/// Temporarily selects LAX on the calling thread using the standalone provider.
#[cfg(not(native_framework_libcore))]
pub(crate) struct ThreadPolicyScope {
    previous: *const std::ffi::c_void,
}

#[cfg(not(native_framework_libcore))]
impl ThreadPolicyScope {
    pub(crate) fn lax() -> Self {
        let previous = unsafe { native_block_guard_abi::native_block_guard_get_thread_policy() };
        unsafe { native_block_guard_abi::native_block_guard_set_thread_lax() };
        Self { previous }
    }
}

#[cfg(not(native_framework_libcore))]
impl Drop for ThreadPolicyScope {
    fn drop(&mut self) {
        unsafe {
            native_block_guard_abi::native_block_guard_set_thread_policy(self.previous);
            native_block_guard_abi::native_block_guard_release_thread_policy(self.previous);
        }
    }
}
