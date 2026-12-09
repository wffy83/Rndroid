// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder-facing implementation for the Restrictions owner.
//!
//! The concrete transaction adapter is kept in this owner-specific crate so
//! system_server publication can inject the authoritative User, DevicePolicy,
//! Package, and broadcast dependencies without copying their state here.  Broadcast delivery is
//! deliberately delegated to the existing ActivityManager owner: this service creates neither a
//! callback object nor a thread that could change Android's asynchronous receiver/death rules.

#![allow(missing_docs)]

// The client and service compile this owner-local typed adapter separately; each direction uses
// half of it, so the other half is intentionally retained for the counterpart crate.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[allow(dead_code)]
mod wire;

mod production;
pub use production::*;

use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::INativeRestrictions::{
    BnNativeRestrictions, INativeRestrictions,
};
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativePersistableBundle::NativePersistableBundle as AidlPersistableBundle;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionsBundle::NativeRestrictionsBundle as AidlRestrictionsBundle;
use native_restrictions_service_aidl::aidl::com::android::server::restrictions::nativerestrictions::NativeRestrictionsLocalApprovalIntent::NativeRestrictionsLocalApprovalIntent as AidlLocalApprovalIntent;
use native_restrictions_state::{RestrictionsAuthority, RestrictionsCaller, RestrictionsError};
use std::sync::Arc;

/// Unpublished owner service.  The native system-server host remains solely responsible for
/// publishing this Binder as `Context.RESTRICTIONS_SERVICE` after all injected owners are ready.
struct NativeRestrictionsService {
    authority: Arc<RestrictionsAuthority>,
}

impl NativeRestrictionsService {
    fn new(authority: Arc<RestrictionsAuthority>) -> Self {
        Self { authority }
    }

    fn into_binder(self) -> Strong<dyn INativeRestrictions> {
        BnNativeRestrictions::new_binder(self, BinderFeatures::default())
    }

    fn caller(transaction: &BinderTransactionContext) -> RestrictionsCaller {
        RestrictionsCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
        }
    }
}

impl Interface for NativeRestrictionsService {}

impl INativeRestrictions for NativeRestrictionsService {
    fn r#getApplicationRestrictions(
        &self,
        package_name: &str,
    ) -> binder::Result<AidlRestrictionsBundle> {
        // AOSP delegates this directly to IUserManager without clearCallingIdentity.  Its owner
        // therefore receives the original app caller and enforces the same package/user rules.
        let transaction = BinderTransactionContext::capture();
        let restrictions = self
            .authority
            .get_application_restrictions(Self::caller(&transaction), package_name)
            .map_err(authority_status)?;
        wire::application_restrictions_to_aidl(&restrictions).map_err(illegal_state)
    }

    fn r#getApplicationRestrictionsPerAdminForUser(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> binder::Result<Vec<AidlRestrictionsBundle>> {
        // The framework calls the DevicePolicy internal owner under the original identity.
        let transaction = BinderTransactionContext::capture();
        let restrictions = self
            .authority
            .get_application_restrictions_per_admin_for_user(
                Self::caller(&transaction),
                user_id,
                package_name,
            )
            .map_err(authority_status)?;
        restrictions
            .iter()
            .map(|restriction| {
                wire::application_restrictions_to_aidl(restriction).map_err(illegal_state)
            })
            .collect()
    }

    fn r#hasRestrictionsProvider(&self) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        // `RestrictionsManagerService` clears identity only around the DPM provider lookup.
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .has_restrictions_provider(caller.user_id())
            .map_err(authority_status)
    }

    fn r#requestPermission(
        &self,
        package_name: &str,
        request_type: &str,
        request_id: &str,
        request_data: &AidlPersistableBundle,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        // Parcel parsing is completed before the privileged identity scope, like Java Binder
        // unmarshalling.  A malformed owner-specific parcel is an argument error, never a
        // partially delivered request.
        let request_data =
            wire::persistable_restrictions_from_aidl(request_data).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .request_permission(caller, package_name, request_type, request_id, request_data)
            .map_err(authority_status)
    }

    fn r#createLocalApprovalIntent(&self) -> binder::Result<Option<AidlLocalApprovalIntent>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .create_local_approval_intent(caller.user_id())
            .map(|intent| intent.as_ref().map(wire::local_approval_intent_to_aidl))
            .map_err(authority_status)
    }

    fn r#notifyPermissionResponse(
        &self,
        package_name: &str,
        response: &AidlPersistableBundle,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let response =
            wire::persistable_restrictions_from_aidl(response).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .notify_permission_response(caller, package_name, response)
            .map_err(authority_status)
    }
}

fn authority_status(error: RestrictionsError) -> Status {
    let message = error.to_string();
    match error {
        RestrictionsError::Security(_) => security(message),
        RestrictionsError::IllegalArgument(_) => illegal_argument(message),
        RestrictionsError::IllegalState(_) | RestrictionsError::Environment(_) => {
            illegal_state(message)
        }
        RestrictionsError::Original(original) =>
            native_binder_failure_sdk::callback_failure_with_status(original,
                Status::from(binder::StatusCode::UNKNOWN_ERROR)),
    }
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}
