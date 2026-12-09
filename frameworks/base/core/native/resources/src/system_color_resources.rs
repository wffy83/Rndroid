// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResourcesImpl's system complex-color load/cache path. ColorStateList owns selector inflation.
use super::{ensure_system, SystemResources};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_color_state_list_client::{ColorStateList, WeakColorStateList};
use native_framework_resources::themed_resource_cache::need_new_resources;
use native_framework_resources::{PackageResourcesError, ResolvedResourceValue};
use std::ffi::{c_char, CString};
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;

extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, message: *const c_char) -> i32;
}

pub(super) fn invalid(weak: &WeakColorStateList, changes: u32) -> bool {
    weak.upgrade().map_or(true, |entry| {
        changes != 0 && need_new_resources(changes, entry.factory_changing_configurations())
    })
}

impl SystemResources {
    pub(super) fn verify_preload_config(
        &self,
        changes: u32,
        allow: u32,
        id: u32,
        kind: &str,
    ) -> bool {
        if changes & !(0x4000_0000 | 0x1000 | allow) == 0 {
            return true;
        }
        let name = self
            .assets
            .resource_name(id)
            .unwrap_or_else(|_| "?".to_owned());
        let message = CString::new(format!(
            "Preloaded {kind} resource #0x{id:x} ({name}) that varies with configuration!!"
        ))
        .expect("resource name without NUL");
        // SAFETY: Both strings are terminated and borrowed synchronously by the original liblog.
        unsafe { __android_log_write(5, b"Resources\0".as_ptr().cast(), message.as_ptr()) };
        false
    }

    pub(super) fn load_color(
        &self,
        value: &ResolvedResourceValue,
    ) -> Result<ColorStateList, PackageResourcesError> {
        super::complex_color_resources::load_system(self, value, None)
    }
}

#[cfg(not(native_framework_libcore))]
pub(super) unsafe extern "C" fn load_color_value(
    value: *const native_framework_resources::SystemResourceValue,
    failure: *mut *mut c_void,
) -> *mut c_void {
    failure.write(std::ptr::null_mut());
    let result = (|| {
        let resources = ensure_system()?;
        let value = resources
            .assets
            .borrow_resource_value(&*value)
            .map_err(super::package_resources::resource_failure)?;
        resources.load_color(&value).map_err(super::package_resources::resource_failure)
    })();
    match result {
        Ok(color) => color.into_native_handle(),
        Err(cause) => {
            failure.write(cause.into_owned_handle());
            std::ptr::null_mut()
        }
    }
}
/// Unthemed Resources.getColorStateList entry; all recursion returns to this ResourcesImpl.
///
/// # Safety
/// Failure storage is writable. Adopt the returned handle or owned CF exactly once.
#[cfg(not(native_framework_libcore))]
pub(super) unsafe extern "C" fn native_system_resources_load_color(
    id: u32,
    failure: *mut *mut c_void,
) -> *mut c_void {
    failure.write(std::ptr::null_mut());
    match system_color(id) {
        Ok(color) => color.into_native_handle(),
        Err(cause) => {
            failure.write(cause.into_owned_handle());
            std::ptr::null_mut()
        }
    }
}


#[cfg(not(native_framework_libcore))]
fn system_color(id: u32) -> Result<ColorStateList, native_handler_runtime::CallbackFailure> {
    let resources = ensure_system()?;
    let value = resources.assets.resolve_resource(id, 0, true)
        .map_err(super::package_resources::resource_failure)?;
    resources.load_color(&value).map_err(super::package_resources::resource_failure)
}

#[cfg(native_framework_libcore)]
pub(crate) fn system_color_value(value: &ResolvedResourceValue)
    -> Result<ColorStateList, native_handler_runtime::CallbackFailure> {
    let resources = ensure_system()?;
    let value = resources.assets.bind_value(value);
    resources.load_color(&value).map_err(super::package_resources::resource_failure)
}
