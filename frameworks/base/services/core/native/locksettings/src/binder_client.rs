// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Stub.asInterface local dispatch, using the existing shared Framework Binder owner.
//! The local C table retains original producer errors; diagnostic text is not a Throwable.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(all(target_os = "android", native_services_image))]
use native_framework::native_framework_binder_client;
#[cfg(native_services_image)]
use native_framework::native_framework_service_manager;
#[cfg(all(not(native_services_image), native_framework_libcore))]
use crate::native_framework_service_manager;
#[cfg(all(not(native_services_image), not(native_framework_libcore)))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::{SpIBinder, Strong};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
pub use crate::binder_wire::lock_settings::{
    ICheckCredentialProgressCallback::{BnCheckCredentialProgressCallback, ICheckCredentialProgressCallback},
    INativeLockSettings::{BnNativeLockSettings, INativeLockSettings},
    NativeCredentialCheckResult::NativeCredentialCheckResult as CredentialCheckResult,
};
#[cfg(not(native_framework_libcore))]
use native_lock_settings_aidl::aidl::com::android::server::locksettings::nativeowner::
    INativeLockSettings::INativeLockSettings;
pub use native_strong_auth_tracker_aidl::aidl::android::app::trust::IStrongAuthTracker::{
    BnStrongAuthTracker, IStrongAuthTracker,
};
#[cfg(native_framework_libcore)]
pub use crate::native_lock_settings_internal::LockscreenCredential;
#[cfg(not(native_framework_libcore))]
pub use native_lock_settings_internal_client::LockscreenCredential;
#[cfg(not(native_framework_libcore))]
pub use native_lock_settings_aidl::aidl::com::android::internal::widget::ICheckCredentialProgressCallback::{
    BnCheckCredentialProgressCallback, ICheckCredentialProgressCallback,
};
#[cfg(not(native_framework_libcore))]
pub use native_lock_settings_aidl::aidl::com::android::server::locksettings::nativeowner::
    NativeCredentialCheckResult::NativeCredentialCheckResult as CredentialCheckResult;
use std::ffi::c_void;

pub const DESCRIPTOR: &str = "com.android.server.locksettings.nativeowner.INativeLockSettings";
pub type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);
/// Owned original error reference; null object means success. Allocating owner supplies release.
/// The optional failure is one independent shared Runtime lease, not the boxed owner's layout.
#[repr(C)]
pub struct ReadyErrorRef {
    pub object: *mut c_void,
    pub pending: bool,
    pub describe: Option<unsafe extern "C" fn(*const c_void, Text, *mut c_void)>,
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
    pub original_failure: *mut c_void,
}
pub type Complete = unsafe extern "C" fn(*mut c_void, ReadyErrorRef);
#[repr(C)]
pub struct LockSettingsTable {
    pub system_ready: unsafe extern "C" fn(*mut c_void, Complete, *mut c_void),
    pub set_strong_auth_tracker: unsafe fn(*mut c_void, &SpIBinder, bool) -> binder::Result<()>,
    // Same-platform Rust callable, not an APP/C ABI or a second service authority.
    pub get_separate_profile_challenge_enabled:
        unsafe fn(*mut c_void, i32) -> Result<bool, LockSettingsQueryError>,
    // Same owner and thread as the original local getCredentialType call.
    pub get_credential_type: unsafe fn(*mut c_void, i32) -> Result<i32, LockSettingsQueryError>,
    // Original local getBoolean remains on this caller thread and authority.
    pub get_boolean: unsafe fn(*mut c_void, Option<&[u16]>, bool, i32)
        -> Result<bool, LockSettingsQueryError>,
    pub check_credential: unsafe fn(*mut c_void, Option<&LockscreenCredential>, i32,
        Option<&Strong<dyn ICheckCredentialProgressCallback>>) -> binder::Result<CredentialCheckResult>,
    pub get_strong_auth_for_user: unsafe fn(*mut c_void, i32) -> binder::Result<i32>,
    pub user_present: unsafe fn(*mut c_void, i32) -> binder::Result<()>,
}

/// Retains a real Binder error or the local owner's original uncaught failure.
pub enum LockSettingsQueryError {
    Framework(binder::Status),
    Original(CallbackFailure),
}
impl LockSettingsQueryError {
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Framework(status) =>
                native_binder_death::failure::status_to_callback_failure(status),
            Self::Original(failure) => failure,
        }
    }
    pub fn into_status(self) -> binder::Status {
        match self {
            Self::Framework(status) => status,
            Self::Original(failure) =>
                native_binder_death::failure::callback_failure_to_status(failure),
        }
    }
}

/// Preserves the original producer's error object until the caller finishes handling it.
/// Debug is diagnostic-only; it does not change the exception's type or invent a stack.
pub struct OwnerError(ReadyErrorRef);
impl OwnerError {
    pub fn is_pending(&self) -> bool { self.0.pending }
    fn take_original_failure(&mut self) -> Option<CallbackFailure> {
        let original = std::mem::replace(&mut self.0.original_failure, std::ptr::null_mut());
        if original.is_null() { None } else {
            Some(unsafe { CallbackFailure::from_owned_handle(original) })
        }
    }
}
unsafe extern "C" fn text(output: *mut c_void, bytes: *const u8, length: usize) {
    *output.cast::<String>() = std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
        .expect("LockSettings owner diagnostic is UTF-8").to_owned();
}
impl std::fmt::Debug for OwnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut message = String::new();
        unsafe { (self.0.describe.expect("owner error readout"))(
            self.0.object, text, (&mut message as *mut String).cast()); }
        f.write_str(&message)
    }
}
impl Drop for OwnerError {
    fn drop(&mut self) {
        drop(self.take_original_failure());
        unsafe { (self.0.release.expect("owner error release"))(self.0.object); }
    }
}
#[derive(Debug)]
pub enum ReadyCallError { Owner(OwnerError), Pending(&'static str) }
impl ReadyCallError {
    /// Consumes only a genuine producer Throwable projection. A diagnostic-only or Pending
    /// result returns the same owner error, never a fabricated Throwable/reportWtf success.
    pub fn into_original_failure(self) -> Result<CallbackFailure, Self> {
        match self {
            Self::Owner(mut error) => match error.take_original_failure() {
                Some(original) => Ok(original),
                None => Err(Self::Owner(error)),
            },
            error => Err(error),
        }
    }
}
#[derive(Debug)]
pub enum LookupError {
    ServiceManager(native_binder_death::BinderFailure),
    Interface(binder::StatusCode),
}
impl LookupError {
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::ServiceManager(error) => CallbackFailure::new(error),
            Self::Interface(error) =>
                native_binder_death::failure::status_to_callback_failure(error.into()),
        }
    }
}
enum Endpoint { Local(LocalInterface), Proxy(Strong<dyn INativeLockSettings>) }
pub struct LockSettingsClient(Endpoint);
impl LockSettingsClient {
    /// Reads the original service's synchronized Framework tracker.
    pub fn get_strong_auth_for_user(&self, user: i32) -> binder::Result<i32> {
        match &self.0 {
            Endpoint::Local(local) => unsafe {
                (local.table::<LockSettingsTable>().get_strong_auth_for_user)(local.context(), user)
            },
            Endpoint::Proxy(service) => service.getStrongAuthForUser(user),
        }
    }

    /// Delivers the original LockSettings message for a user-present event.
    pub fn user_present(&self, user: i32) -> binder::Result<()> {
        match &self.0 {
            Endpoint::Local(local) => unsafe {
                (local.table::<LockSettingsTable>().user_present)(local.context(), user)
            },
            Endpoint::Proxy(service) => service.userPresent(user),
        }
    }

    pub fn check_credential(&self, credential: &LockscreenCredential, user: i32,
        progress: Option<&Strong<dyn ICheckCredentialProgressCallback>>) -> binder::Result<CredentialCheckResult> {
        match &self.0 {
            Endpoint::Local(local) => unsafe { (local.table::<LockSettingsTable>().check_credential)(
                local.context(), Some(credential), user, progress) },
            Endpoint::Proxy(service) => service.checkCredential(Some(credential), user, progress),
        }
    }

    /// The original permission-checked read, preserving local failures and remote status.
    pub fn get_boolean(&self, key: Option<&[u16]>, default: bool, user: i32)
        -> Result<bool, LockSettingsQueryError> {
        match &self.0 {
            Endpoint::Local(local) => unsafe {
                (local.table::<LockSettingsTable>().get_boolean)(
                    local.context(), key, default, user)
            },
            Endpoint::Proxy(service) => service.getBoolean(key, default, user)
                .map_err(LockSettingsQueryError::Framework),
        }
    }
    /// Original getCredentialType with the actual producer's owned error intact.
    pub fn get_credential_type(&self, user: i32) -> Result<i32, LockSettingsQueryError> {
        match &self.0 {
            Endpoint::Local(local) => unsafe {
                (local.table::<LockSettingsTable>().get_credential_type)(local.context(), user)
            },
            Endpoint::Proxy(service) => service.getCredentialType(user)
                .map_err(LockSettingsQueryError::Framework),
        }
    }
    /// Direct local read stays on this thread; a proxy uses the original dedicated transaction.
    pub fn get_separate_profile_challenge_enabled(&self, user: i32)
        -> Result<bool, LockSettingsQueryError> {
        match &self.0 {
            Endpoint::Local(local) => unsafe {
                (local.table::<LockSettingsTable>().get_separate_profile_challenge_enabled)(
                    local.context(), user)
            },
            Endpoint::Proxy(service) => service.getSeparateProfileChallengeEnabled(user)
                .map_err(LockSettingsQueryError::Framework),
        }
    }
    /// The original permission-checked registration on this service, with no identity clear.
    /// Local calls retain the original Binder object and execute on the caller's thread.
    pub fn register_strong_auth_tracker(&self, tracker: SpIBinder) -> binder::Result<()> {
        self.set_strong_auth_tracker(tracker, true)
    }

    pub fn unregister_strong_auth_tracker(&self, tracker: SpIBinder) -> binder::Result<()> {
        self.set_strong_auth_tracker(tracker, false)
    }

    fn set_strong_auth_tracker(&self, tracker: SpIBinder, register: bool) -> binder::Result<()> {
        match &self.0 {
            Endpoint::Local(local) => unsafe {
                (local.table::<LockSettingsTable>().set_strong_auth_tracker)(
                    local.context(), &tracker, register)
            },
            Endpoint::Proxy(service) => {
                let tracker = tracker.into_interface()?;
                if register { service.registerStrongAuthTracker(&tracker) }
                else { service.unregisterStrongAuthTracker(&tracker) }
            }
        }
    }
    /// Original getService followed by nullable asInterface, at SystemServer's startup point.
    pub fn get_service() -> Result<Option<Self>, LookupError> {
        native_framework_service_manager::get_service("lock_settings")
            .map_err(LookupError::ServiceManager)?
            .map(Self::as_interface).transpose()
    }
    fn as_interface(binder: SpIBinder) -> Result<Self, LookupError> {
        if let Some(local) = LocalInterface::query(&binder, DESCRIPTOR) {
            Ok(Self(Endpoint::Local(local)))
        } else {
            binder.into_interface().map(|service| Self(Endpoint::Proxy(service)))
                .map_err(LookupError::Interface)
        }
    }
    pub fn system_ready(&self) -> Result<(), ReadyCallError> {
        match &self.0 {
            Endpoint::Local(local) => {
                let mut output = None;
                unsafe { (local.table::<LockSettingsTable>().system_ready)(local.context(), complete,
                    (&mut output as *mut Option<Result<(), ReadyCallError>>).cast()); }
                output.expect("LockSettings synchronous completion omitted")
            }
            // SystemServer and LSS are the same original process. A non-local reached owner
            // needs its real systemReady wire implementation, not a false local success.
            Endpoint::Proxy(_service) => Err(ReadyCallError::Pending("remote systemReady wire")),
        }
    }
}
unsafe extern "C" fn complete(output: *mut c_void, error: ReadyErrorRef) {
    *output.cast::<Option<Result<(), ReadyCallError>>>() = Some(if error.object.is_null() {
        Ok(())
    } else { Err(ReadyCallError::Owner(OwnerError(error))) });
}
