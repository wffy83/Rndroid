// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManagerInternal edge used after Storage clears Binder identity.
//! The C capability retains the original Package snapshot authority, never package facts.
use super::PackageSnapshotAuthority;
use native_framework::native_context_abi::StatusRef;
use std::{ffi::c_void, sync::Arc};

#[repr(C)]
/// Retained PackageManagerInternal C capability for Storage's identity-cleared instant query.
pub struct StoragePackageLocal {
    context: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    instant: unsafe extern "C" fn(
        *const c_void,
        *const u8,
        usize,
        u32,
        *mut c_void,
        unsafe extern "C" fn(*mut c_void, bool, StatusRef),
    ),
}
// Context is an Arc to the original lock-protected Package authority; calls are synchronous.
unsafe impl Send for StoragePackageLocal {}
unsafe impl Sync for StoragePackageLocal {}
impl Clone for StoragePackageLocal {
    fn clone(&self) -> Self {
        unsafe {
            (self.retain)(self.context);
        }
        Self {
            context: self.context,
            retain: self.retain,
            release: self.release,
            instant: self.instant,
        }
    }
}
impl Drop for StoragePackageLocal {
    fn drop(&mut self) {
        unsafe {
            (self.release)(self.context);
        }
    }
}
impl StoragePackageLocal {
    /// Queries the live Package user state with the current, already-cleared Binder identity.
    pub fn is_instant_app(&self, package: &str, user: u32) -> binder::Result<bool> {
        unsafe extern "C" fn receive(context: *mut c_void, value: bool, status: StatusRef) {
            *context.cast::<Option<binder::Result<bool>>>() =
                Some(status.copy_result().map(|()| value));
        }
        let mut result: Option<binder::Result<bool>> = None;
        unsafe {
            (self.instant)(
                self.context,
                package.as_ptr(),
                package.len(),
                user,
                (&mut result as *mut Option<binder::Result<bool>>).cast(),
                receive,
            );
        }
        result.expect("synchronous Package local query")
    }
}
impl PackageSnapshotAuthority {
    /// Retains this authority through C callbacks; copies no Package facts or mutable state.
    pub fn storage_local_queries(&self) -> StoragePackageLocal {
        unsafe extern "C" fn retain(context: *const c_void) {
            Arc::increment_strong_count(context.cast::<PackageSnapshotAuthority>());
        }
        unsafe extern "C" fn release(context: *const c_void) {
            drop(Arc::from_raw(context.cast::<PackageSnapshotAuthority>()));
        }
        unsafe extern "C" fn instant(
            context: *const c_void,
            name: *const u8,
            length: usize,
            user: u32,
            output: *mut c_void,
            complete: unsafe extern "C" fn(*mut c_void, bool, StatusRef),
        ) {
            let result = (|| -> binder::Result<bool> {
                let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
                // This capability implements the actual Storage consumer after clearIdentity,
                // not the arbitrary-app canViewInstantApps/instant-access-grant API.
                if !matches!(caller.calling_uid(), 0 | 1000) {
                    return Err(binder::Status::new_exception_str(
                        binder::ExceptionCode::SECURITY,
                        Some("Storage PackageManagerInternal query requires cleared identity"),
                    ));
                }
                let authority = &*context.cast::<PackageSnapshotAuthority>();
                let package = std::str::from_utf8(std::slice::from_raw_parts(name, length))
                    .expect("Package local UTF-8");
                let snapshot = authority.snapshot.read().map_err(|_| {
                    binder::Status::new_exception_str(
                        binder::ExceptionCode::ILLEGAL_STATE,
                        Some("Package snapshot lock poisoned"),
                    )
                })?;
                // ComputerEngine.isInstantAppInternalBody: SYSTEM canViewInstantApps, and
                // user-state default is consulted even if the package is not installed.
                Ok(snapshot.settings.package(package).is_some()
                    && snapshot
                        .user_states
                        .state(user, package)
                        .map_or(false, |state| state.instant_app))
            })();
            match result {
                Ok(value) => complete(output, value, StatusRef::OK),
                Err(error) => complete(output, false, StatusRef::borrow(&error)),
            }
        }
        StoragePackageLocal {
            context: Arc::into_raw(Arc::new(self.clone())).cast(),
            retain,
            release,
            instant,
        }
    }
}
