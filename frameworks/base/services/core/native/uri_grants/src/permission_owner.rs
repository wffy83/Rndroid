// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-Activity UriPermissionOwner, distinct from the external Binder
//! owner registration map. Cold Home creates it even when NeededUriGrants is null.

use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::LocalService;
use crate::native_uri_grants::{GrantUri, NativeUriGrantsAuthority, NeededUriGrants,
    UriGrantError, UriPermissionOwnerHandle};
use std::any::Any;
use std::ops::Deref;
use std::sync::{Arc, Mutex, Weak};

struct Registration {
    authority: NativeUriGrantsAuthority,
    handle: UriPermissionOwnerHandle,
}

impl Drop for Registration {
    fn drop(&mut self) { let _ = self.authority.remove_owner(self.handle); }
}

/// The original owner allocation retained by ActivityRecord.uriPermissions.
pub struct UriPermissionOwner {
    // Same mUgmInternal lease captured at new UriPermissionOwner, not a lookup
    // performed when revoking the owner's permissions later.
    service: Option<Arc<LocalService>>,
    // Internal back-reference avoids the Record -> owner -> Record strong cycle.
    // Every outward/active reference below retains the same whole Record instead.
    record: Option<Weak<dyn Any + Send + Sync>>,
    // Original mOwner String in the LocalService.newUriPermissionOwner path, not an owner id.
    // The returned ExternalToken is its only outward allocation root; this owner never stores
    // that strong Binder again, so the original private cache edge cannot form a Native cycle.
    #[allow(dead_code)] // Original mOwner is read by the unselected diagnostic toString/dump.
    external_name: Option<Vec<u16>>,
    // Original synchronized(this), distinct from the short Rust field loan.
    monitor: native_framework::native_monitor_client::Monitor,
    registration: Mutex<Option<Registration>>,
}

impl UriPermissionOwner {
    /// Original constructor: no external token, registry insertion or grants.
    pub fn new(service: Option<Arc<LocalService>>, record: Weak<dyn Any + Send + Sync>)
        -> Arc<Self> {
        Arc::new(Self { service, record: Some(record), external_name: None,
            monitor: native_framework::native_monitor_client::Monitor::new(),
            registration: Mutex::new(None) })
    }

    /// Active/outward lease retains this owner and its actual whole Record.
    pub fn reference(self: &Arc<Self>, record: Arc<dyn Any + Send + Sync>)
        -> UriPermissionOwnerReference {
        debug_assert!(self.record.as_ref().map_or(false,
            |original| Weak::ptr_eq(original, &Arc::downgrade(&record))));
        UriPermissionOwnerReference { permission_owner: self.clone(), record }
    }

    /// Original removeUriPermissions(READ|WRITE).
    pub fn remove_uri_permissions(&self) -> Result<(), CallbackFailure> {
        self.remove_uri_permission(None, 3, None, -1)
    }

    /// Original LocalService factory folds the fresh owner and its first/only getExternalToken
    /// into one ownership transfer. No owner escapes independently before that return. Later
    /// fromExternalToken calls retain the same owner but never construct another token.
    #[cfg(target_os = "android")]
    pub fn new_external_token(service: Arc<LocalService>, name: Vec<u16>)
        -> Result<binder::SpIBinder, CallbackFailure> {
        let owner = Arc::new(Self { service: Some(service), record: None,
            external_name: Some(name), monitor: native_framework::native_monitor_client::Monitor::new(),
            registration: Mutex::new(None) });
        native_framework::native_framework_binder::new_uri_permission_owner_token(owner)
            .ok_or_else(native_framework::native_throwable_sdk::out_of_memory_failure)
    }

    pub(crate) fn grant_from_intent(&self, authority: &NativeUriGrantsAuthority,
        needed: &NeededUriGrants) -> Result<(), UriGrantError> {
        let _monitor = self.monitor.enter();
        let current = self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|registration| registration.handle);
        if let Some(handle) = current {
            return authority.grant_unchecked(needed, Some(handle));
        }
        let registration = Registration { authority: authority.clone(),
            handle: authority.register_activity_owner()? };
        authority.grant_unchecked(needed, Some(registration.handle))?;
        self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(registration);
        Ok(())
    }

    /// Original nullable-filter/mode remove, on the same entries as permission checks.
    pub fn remove_uri_permission(&self, grant_uri: Option<&GrantUri>, mode: u32,
        target_package: Option<&str>, target_user: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if grant_uri.is_none() && mode & 3 == 3 && target_package.is_none() && target_user == -1 {
            let removed = self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(removed);
        } else {
            let registration = self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(registration) = registration.as_ref() {
                registration.authority.revoke_from_owner(registration.handle, grant_uri.cloned(),
                    mode, target_package, target_user).map_err(CallbackFailure::new)?;
            }
        }
        Ok(())
    }

    /// The same captured LocalService identity, for the real owner-side receiver.
    pub fn service(&self) -> Option<&Arc<LocalService>> { self.service.as_ref() }
}

#[cfg(target_os = "android")]
impl native_framework::native_framework_binder::UriPermissionOwnerExternalToken for UriPermissionOwner {
    fn remove_all_uri_permissions(&self, mode: u32) -> Result<(), CallbackFailure> {
        self.remove_uri_permission(None, mode, None, -1)
    }
}

/// Cloning retains the same owner allocation, Record and service code lifetime.
#[derive(Clone)]
pub struct UriPermissionOwnerReference {
    permission_owner: Arc<UriPermissionOwner>,
    record: Arc<dyn Any + Send + Sync>,
}
impl Deref for UriPermissionOwnerReference {
    type Target = UriPermissionOwner;
    fn deref(&self) -> &Self::Target { &self.permission_owner }
}
impl UriPermissionOwnerReference {
    /// Original mOwner object identity; never reconstructs a Record from a Task ID.
    pub fn record(&self) -> &Arc<dyn Any + Send + Sync> { &self.record }
}

impl UriPermissionOwner {
    /// Original synchronized dump of the authority's read and write owner edges.
    pub fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        for read in [true,false] {
            let entries = self.registration.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().and_then(|registration| registration.authority.owner_entries(registration.handle, read));
            if let Some(entries) = entries {
                let mut units=prefix.to_vec();units.extend(if read{"readUriPermissions="}else{"writeUriPermissions="}.encode_utf16());
                let completion=native_framework::native_fast_print_writer::write_units(writer, &units);
                match completion {native_framework::native_fast_print_writer::CallResult::Complete=>(),
                    other=>return Err(native_framework::native_throwable_sdk::callback_failure_from_print_completion(other))}
                let completion = native_framework::native_fast_print_writer::write_line(writer,
                    &format!("[{entries}]").encode_utf16().collect::<Vec<_>>());
                match completion {native_framework::native_fast_print_writer::CallResult::Complete=>(),
                    other=>return Err(native_framework::native_throwable_sdk::callback_failure_from_print_completion(other))}
            }
        }
        Ok(())
    }
}
