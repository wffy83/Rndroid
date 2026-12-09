// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder transports for the Android 14 ShortcutService owner.

#![allow(missing_docs)]

// The wire module is shared with the client crate.  Each side intentionally uses only
// its half of the bidirectional Android Binder projection.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

mod system_server;
#[cfg(target_os = "android")]
mod boot;
#[cfg(target_os = "android")]
mod lifecycle;
#[cfg(target_os = "android")]
pub use lifecycle::ShortcutLifecycle;
#[cfg(target_os = "android")]
mod local_service;
#[cfg(target_os = "android")]
pub use local_service::ShortcutServiceInternal;
#[allow(dead_code)]
mod wire;
/// Same Shortcut owner full Parcelable transport, also used by LauncherApps'
/// original LocalService read. This does not create a second DTO or C interface.
pub fn shortcut_info_to_parcel(info: &crate::native_shortcut_state::ShortcutInfo) -> Result<
    native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::NativeShortcutInfo::NativeShortcutInfo,
    crate::native_shortcut_state::ShortcutError> { wire::shortcut_to_aidl(info) }

#[cfg(target_os = "android")]
use native_framework::{native_intent as original_intent,
    native_intent_sdk_owner as original_intent_owner, native_uri as original_uri};

pub use system_server::*;

use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, Strong,
};
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::{
    INativePinItemRequest::{BnNativePinItemRequest, INativePinItemRequest},
    INativePinResultCallback::INativePinResultCallback,
    INativeShortcut::{BnNativeShortcut, INativeShortcut},
    NativeIntent::NativeIntent,
    NativePinRequest::NativePinRequest,
    NativeShareShortcut::NativeShareShortcut,
    NativeShortcutInfo::NativeShortcutInfo,
    NativeShortcutMutation::NativeShortcutMutation,
    NativeShortcutMutationResult::NativeShortcutMutationResult,
    NativeShortcutQuery::NativeShortcutQuery,
    NativeUsageLimit::NativeUsageLimit,
};
use crate::native_shortcut_state::{
    CallerIdentity, PinRequestState, PinResultCallback, ShortcutAuthority, ShortcutError,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub const SHORTCUT_SERVICE_NAME: &str = "shortcut";

pub(crate) trait ShortcutBinderReadiness: Send + Sync {
    /// ServiceManager publication is the external reachability boundary.  This owner-local gate
    /// therefore only closes Binder work during teardown; it must not create a second readiness
    /// phase between `addService("shortcut")` and the host's bookkeeping callback.
    fn require_shortcut_active(&self) -> Result<(), ShortcutError>;
}

#[derive(Clone)]
pub struct NativeShortcutService {
    authority: Arc<ShortcutAuthority>,
    readiness: Arc<dyn ShortcutBinderReadiness>,
}

impl NativeShortcutService {
    pub(crate) fn new(
        authority: Arc<ShortcutAuthority>,
        readiness: Arc<dyn ShortcutBinderReadiness>,
    ) -> Self {
        Self {
            authority,
            readiness,
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeShortcut> {
        BnNativeShortcut::new_binder(self, BinderFeatures::default())
    }

    pub fn authority(&self) -> Arc<ShortcutAuthority> {
        self.authority.clone()
    }

    fn caller(transaction: &BinderTransactionContext) -> CallerIdentity {
        CallerIdentity {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid().max(0) as u32,
        }
    }

    fn require_active(&self) -> binder::Result<()> {
        self.readiness
            .require_shortcut_active()
            .map_err(shortcut_status)
    }
}

impl Interface for NativeShortcutService {}

impl INativeShortcut for NativeShortcutService {
    fn r#mutate(
        &self,
        mutation: &NativeShortcutMutation,
    ) -> binder::Result<NativeShortcutMutationResult> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let mutation = wire::mutation_from_aidl(mutation).map_err(shortcut_status)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .mutate(caller, mutation)
            .and_then(|result| wire::mutation_result_to_aidl(&result))
            .map_err(shortcut_status)
    }

    fn r#query(&self, query: &NativeShortcutQuery) -> binder::Result<Vec<NativeShortcutInfo>> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let query_kind = query.r#kind;
        let query = wire::query_from_aidl(query).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        let shortcuts = if query_kind == wire::QUERY_LAUNCHER {
            let calling_package = query
                .calling_package
                .as_deref()
                .ok_or_else(|| illegal_argument("launcher query requires callingPackage"))?;
            self.authority
                .query_launcher(caller, calling_package, &query)
        } else {
            self.authority.query_publisher(caller, &query)
        }
        .map_err(shortcut_status)?;
        shortcuts.iter().map(wire::shortcut_to_aidl).collect::<Result<_, _>>()
            .map_err(shortcut_status)
    }

    fn r#getShareTargets(
        &self,
        calling_package: &str,
        filter: &NativeIntent,
        user_id: i32,
    ) -> binder::Result<Vec<NativeShareShortcut>> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let filter = wire::intent_from_aidl(filter).map_err(illegal_argument)?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .get_share_targets(caller, calling_package, &filter, user_id)
            .and_then(|targets| targets.iter().map(wire::share_to_aidl).collect())
            .map_err(shortcut_status)
    }

    fn r#isSharingShortcut(
        &self,
        user_id: i32,
        calling_package: &str,
        package_name: &str,
        shortcut_id: &str,
        filter: &NativeIntent,
    ) -> binder::Result<bool> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let filter = wire::intent_from_aidl(filter).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .is_sharing_shortcut(
                caller,
                calling_package,
                package_name,
                shortcut_id,
                &filter,
                user_id,
            )
            .map_err(shortcut_status)
    }

    fn r#hasShareTargets(
        &self,
        package_name: &str,
        package_to_check: &str,
        user_id: i32,
    ) -> binder::Result<bool> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .has_share_targets(caller, package_name, package_to_check, user_id)
            .map_err(shortcut_status)
    }

    fn r#reportShortcutUsed(
        &self,
        package_name: &str,
        shortcut_id: &str,
        user_id: i32,
    ) -> binder::Result<()> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .report_shortcut_used(caller, package_name, shortcut_id, user_id)
            .map_err(shortcut_status)
    }

    fn r#getUsageLimit(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<NativeUsageLimit> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .usage_limit(caller, package_name, user_id)
            .map(|usage| wire::usage_to_aidl(&usage))
            .map_err(shortcut_status)
    }

    fn r#requestPinShortcut(
        &self,
        request: &NativePinRequest,
        result_callback: Option<&Strong<dyn INativePinResultCallback>>,
    ) -> binder::Result<bool> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let request = wire::pin_from_aidl(request).map_err(shortcut_status)?;
        let callback = result_callback
            .map(|callback| BinderPinResult::new_linked(callback.clone()))
            .transpose()?;
        let callback = callback.map(|callback| callback as Arc<dyn PinResultCallback>);
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .request_pin(caller, request, callback)
            .map_err(shortcut_status)
    }

    fn r#createShortcutResultIntent(
        &self,
        request: &NativePinRequest,
    ) -> binder::Result<Option<Strong<dyn INativePinItemRequest>>> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let request = wire::pin_from_aidl(request).map_err(shortcut_status)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .create_pin_result_request(caller, request)
            .map(|request| {
                request.map(|state| BinderPinItem::into_binder(state, self.readiness.clone()))
            })
            .map_err(shortcut_status)
    }

    fn r#isRequestPinItemSupported(&self, user_id: i32, request_type: i32) -> binder::Result<bool> {
        self.require_active()?;
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self
            .authority
            .is_request_pin_item_supported(user_id, request_type).map_err(shortcut_status)
    }

    fn r#getBackupPayload(&self, user_id: i32) -> binder::Result<Vec<u8>> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .backup_payload(caller, user_id)
            .map_err(shortcut_status)
    }

    fn r#applyRestore(&self, payload: &[u8], user_id: i32) -> binder::Result<()> {
        self.require_active()?;
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let user_id = wire::unsigned(user_id, "userId").map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .apply_restore(caller, payload, user_id)
            .map_err(shortcut_status)
    }
}

struct BinderPinItem {
    state: Arc<PinRequestState>,
    readiness: Arc<dyn ShortcutBinderReadiness>,
}

impl BinderPinItem {
    fn into_binder(
        state: Arc<PinRequestState>,
        readiness: Arc<dyn ShortcutBinderReadiness>,
    ) -> Strong<dyn INativePinItemRequest> {
        BnNativePinItemRequest::new_binder(Self { state, readiness }, BinderFeatures::default())
    }
}

impl Interface for BinderPinItem {}

impl INativePinItemRequest for BinderPinItem {
    fn r#isValid(&self) -> binder::Result<bool> {
        self.readiness
            .require_shortcut_active()
            .map_err(shortcut_status)?;
        let transaction = BinderTransactionContext::capture();
        self.state
            .is_valid(NativeShortcutService::caller(&transaction))
            .map_err(shortcut_status)
    }

    fn r#accept(&self, options: Option<&NativeIntent>) -> binder::Result<bool> {
        self.readiness
            .require_shortcut_active()
            .map_err(shortcut_status)?;
        let transaction = BinderTransactionContext::capture();
        let caller = NativeShortcutService::caller(&transaction);
        let options = options
            .map(wire::intent_from_aidl)
            .transpose()
            .map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.state.accept(caller, options).map_err(shortcut_status)
    }
}

struct BinderPinResult {
    callback: Strong<dyn INativePinResultCallback>,
    died: AtomicBool,
    death: Mutex<Option<(SpIBinder, DeathRecipient)>>,
}

impl BinderPinResult {
    fn new_linked(callback: Strong<dyn INativePinResultCallback>) -> binder::Result<Arc<Self>> {
        let result = Arc::new(Self {
            callback,
            died: AtomicBool::new(false),
            death: Mutex::new(None),
        });
        let mut binder = result.callback.as_binder();
        if binder.is_remote() {
            let weak = Arc::downgrade(&result);
            let mut recipient = DeathRecipient::new(move || {
                if let Some(result) = weak.upgrade() {
                    result.died.store(true, Ordering::Release);
                }
            });
            binder.link_to_death(&mut recipient)?;
            *lock(&result.death) = Some((binder, recipient));
        }
        Ok(result)
    }
}

impl PinResultCallback for BinderPinResult {
    fn on_pin_result(&self, accepted: bool) -> Result<(), String> {
        if self.died.load(Ordering::Acquire) {
            return Ok(());
        }
        self.callback
            .r#onPinResult(accepted)
            .map_err(|error| format!("pin result callback failed: {error:?}"))
    }
}

impl Drop for BinderPinResult {
    fn drop(&mut self) {
        if let Some((mut binder, mut recipient)) = self
            .death
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = binder.unlink_to_death(&mut recipient);
        }
    }
}

fn shortcut_status(error: ShortcutError) -> Status {
    if let ShortcutError::Original(original) = error {
        return native_framework::native_binder_death::failure::callback_failure_to_status(original);
    }
    let message = error.to_string();
    match error {
        ShortcutError::Security(_) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        ShortcutError::InvalidArgument(_) | ShortcutError::NotFound(_) => illegal_argument(message),
        ShortcutError::IllegalState(_) | ShortcutError::UserLocked(_) =>
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message)),
        other => native_framework::native_binder_death::failure::callback_failure_to_status(
            other.into_callback_failure()),
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
