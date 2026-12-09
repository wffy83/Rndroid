// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow original LocalService calls; the shared LocalServices DSO owns the registry.
#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_uri_grants_internal_client;
#[cfg(not(native_services_image))]
extern crate native_uri_grants;

#[cfg(not(native_services_image))]
mod internal_abi;
#[cfg(native_services_image)]
use crate::uri_grants_service::internal_abi;
use internal_abi::{InternalTable, SERVICE};
use native_framework::native_content_runtime::ContentUri;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::LocalService;
use std::sync::Arc;
#[cfg(target_os = "android")]
use crate::native_uri_grants::{GrantIntent, NativeUriGrantsAuthority, NeededUriGrants,
    UriGrantError, UriPermissionOwnerReference};

#[derive(Clone)]
pub struct UriGrantsManagerInternal(Arc<LocalService>);
impl UriGrantsManagerInternal {
    pub fn get() -> Option<Self> { LocalService::get(SERVICE).map(Arc::new).map(Self) }

    #[cfg(target_os = "android")]
    fn authority(&self) -> &NativeUriGrantsAuthority {
        // SERVICE is registered by this Services crate with a boxed clone of the real UGM
        // authority. LocalService retains that allocation for the entire returned borrow.
        unsafe { &*self.0.context().cast::<NativeUriGrantsAuthority>() }
    }

    #[cfg(target_os = "android")]
    pub(crate) fn check_grant_from_intent(&self, caller: u32, package: &str, user: i32,
        intent: &GrantIntent) -> Result<Option<NeededUriGrants>, CallbackFailure> {
        self.authority().check_grant_from_intent(caller, package, user, intent).map_err(grant_failure)
    }
    /// Original UriPermissionOwner captures this same service, not another query.
    #[cfg(target_os = "android")]
    pub fn local_service(&self) -> Arc<LocalService> { Arc::clone(&self.0) }
    /// Original LocalService factory; same captured receiver and ExternalToken allocation.
    #[cfg(target_os = "android")]
    pub fn new_uri_permission_owner(&self, name: &[u16]) -> Result<binder::SpIBinder, CallbackFailure> {
        unsafe { (self.0.table::<InternalTable>().new_owner)(self.0.context(), &self.0, name) }
    }
    /// Original four-argument overload supplies null target package and USER_ALL.
    #[cfg(target_os = "android")]
    pub fn revoke_uri_permission_from_owner(&self, token: Option<&binder::SpIBinder>,
        uri: Option<&ContentUri>, mode: u32, user: i32) -> Result<(), CallbackFailure> {
        unsafe { (self.0.table::<InternalTable>().revoke_from_owner)(
            self.0.context(), token, uri, mode, user, None, -1) }
    }
    /// Same LocalService receiver, called after getUriPermissionsLocked even
    /// when the original NeededUriGrants parameter is null.
    #[cfg(target_os = "android")]
    pub fn grant_uri_permission_unchecked_from_intent(&self,
        needed: Option<&NeededUriGrants>, owner: &UriPermissionOwnerReference)
        -> Result<(), CallbackFailure> {
        if let Some(needed) = needed {
            owner.grant_from_intent(self.authority(), needed).map_err(grant_failure)?;
        }
        Ok(())
    }
    pub fn on_system_ready(&self) -> Result<(), CallbackFailure> {
        let error = unsafe { (self.0.table::<InternalTable>().system_ready)(self.0.context()) };
        outcome(error)
    }
    pub fn check_uri_permission(&self, uri: &ContentUri, user: i32, uid: u32, mode: u32)
        -> Result<bool, CallbackFailure> {
        let mut granted = false;
        let bytes = uri.encoded().as_bytes();
        let error = unsafe { (self.0.table::<InternalTable>().check_uri)(self.0.context(),
            bytes.as_ptr(), bytes.len(), user, uid, mode, &mut granted) };
        outcome(error).map(|()| granted)
    }

    /// Original `UriGrantsManagerInternal.removeUriPermissionsForPackage`, including the
    /// unconditional AMS check-only call. Null package selects all grants for the user.
    pub fn remove_uri_permissions_for_package(&self, package: Option<&str>, user: i32,
        persistable: bool, target_only: bool) -> Result<(), CallbackFailure> {
        let bytes = package.map(str::as_bytes);
        let (name, length) = bytes.map_or((std::ptr::null(), 0), |name| (name.as_ptr(), name.len()));
        let error = unsafe { (self.0.table::<InternalTable>().remove_for_package)(
            self.0.context(), name, length, user, persistable, target_only) };
        outcome(error)
    }
}
#[cfg(target_os = "android")]
pub(crate) fn grant_failure(error: UriGrantError) -> CallbackFailure {
    match error {
        UriGrantError::Security(message) => native_framework::native_throwable_sdk::security_message(
            Some(&message.encode_utf16().collect::<Vec<_>>())),
        UriGrantError::IllegalArgument(message) => native_framework::native_throwable_sdk::illegal_argument_message(
            Some(&message.encode_utf16().collect::<Vec<_>>())),
        error => CallbackFailure::new(error),
    }
}
fn outcome(error: *mut std::ffi::c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
