// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin ownership bindings to the original native linker/library owner. No code lookup
//! registry or namespace policy is held here; inputs are existing Package/ELF facts.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::NonNull,
};

extern "C" {
    fn CreateNativePackageNamespace(
        sdk: i32,
        flags: u32,
        artifact: *const c_char,
        search: *const c_char,
        permitted: *const c_char,
        uses: *const c_char,
        origin: i32,
        error: *mut *mut c_char,
    ) -> *mut c_void;
    fn OpenNativeLibraryForPlatformArtifact(
        path: *const c_char,
        flags: i32,
        error: *mut *mut c_char,
    ) -> *mut c_void;
    fn CloseNativeLibrary(handle: *mut c_void, bridge: bool, error: *mut *mut c_char) -> bool;
    fn NativeLoaderFreeErrorMessage(error: *mut c_char);
    fn access(path: *const c_char, mode: i32) -> i32;
}

/// Original linker reference / owning / native code and callback validity / final Drop.
/// SS consumers retain this reference past release of every foreign lifecycle object;
/// their original NODELETE behavior also protects code escaping through callbacks/CFs.
pub struct NativeLibrary(NonNull<c_void>);
// Only the original linker handle is shared; all policy/state and serialization live there.
unsafe impl Send for NativeLibrary {}
unsafe impl Sync for NativeLibrary {}
impl NativeLibrary {
    /// Same handle, synchronously borrowed by the existing native symbol/owner checks.
    pub fn as_raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }
    /// Loads one fixed trusted platform ELF in the original system/APEX domain. The
    /// caller supplies an installation path, not an APP-controlled library name.
    pub fn open_platform(path: &CStr) -> Result<Self, CallbackFailure> {
        let mut error = std::ptr::null_mut();
        let handle = unsafe {
            OpenNativeLibraryForPlatformArtifact(
                path.as_ptr(),
                2 | 0x1000, /* Bionic RTLD_NOW | RTLD_NODELETE */
                &mut error,
            )
        };
        let message = take_error(error);
        NonNull::new(handle).map(Self).ok_or_else(|| {
            unsatisfied_link_error(
                message
                    .as_deref()
                    .unwrap_or("native platform library load failed"),
            )
        })
    }
}
impl Drop for NativeLibrary {
    fn drop(&mut self) {
        let mut error = std::ptr::null_mut();
        unsafe {
            CloseNativeLibrary(self.0.as_ptr(), false, &mut error);
            NativeLoaderFreeErrorMessage(error);
        }
    }
}

pub(super) fn package_namespace(
    info: &NativeLibraryNamespaceInfo,
    artifact: &Path,
    own: bool,
) -> Result<*mut c_void, CallbackFailure> {
    let artifact = c_string(artifact.as_os_str().as_bytes())?;
    let search = c_string(info.library_search_paths.join(":").as_bytes())?;
    let uses = c_string(info.native_shared_libraries.join(":").as_bytes())?;
    let data = c_string(info.data_dir.as_bytes())?;
    let accessible = own
        || unsafe {
            access(data.as_ptr(), 1 /* X_OK */) == 0
        };
    let flags = u32::from(info.system_app) | (u32::from(info.updated_system_app) << 1);
    let origin = if info.vendor {
        1
    } else if info.product {
        2
    } else {
        0
    };
    let mut error = std::ptr::null_mut();
    let namespace = unsafe {
        CreateNativePackageNamespace(
            info.target_sdk,
            flags,
            artifact.as_ptr(),
            search.as_ptr(),
            if accessible {
                data.as_ptr()
            } else {
                std::ptr::null()
            },
            uses.as_ptr(),
            origin,
            &mut error,
        )
    };
    let message = take_error(error);
    if namespace.is_null() {
        Err(unsatisfied_link_error(
            message
                .as_deref()
                .unwrap_or("native package namespace creation failed"),
        ))
    } else {
        Ok(namespace)
    }
}
fn c_string(bytes: &[u8]) -> Result<CString, CallbackFailure> {
    CString::new(bytes).map_err(|_| native_throwable_sdk::illegal_argument_message(None))
}
fn take_error(error: *mut c_char) -> Option<String> {
    if error.is_null() {
        return None;
    }
    let text = unsafe { CStr::from_ptr(error) }
        .to_string_lossy()
        .into_owned();
    unsafe { NativeLoaderFreeErrorMessage(error) };
    Some(text)
}
pub(super) fn unsatisfied_link_error(message: &str) -> CallbackFailure {
    let message: Vec<u16> = message.encode_utf16().collect();
    unsafe {
        native_throwable_sdk::constructor_failure(
            native_core_oj::native_throwable_sdk_owner::unsatisfied_link_error_string(Some(
                &message,
            )),
        )
    }
}
