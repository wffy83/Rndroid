// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-specific Native AppOps Binder transport.
//!
//! Transactions remain synchronous on Binder pool threads. The transport captures calling
//! UID/PID before the runtime clears identity, validates the first AttributionSource node during
//! unmarshalling-equivalent processing, and owns only Binder token/death bookkeeping. All AppOps
//! policy and state remain in `AppOpsBinderAuthority`; this module creates no thread.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(target_os = "android")]
use native_framework::framework_permission_aidl;
use native_utf16::EncodeUtf16 as _;
mod app_ops_policy;
mod binder_local;
mod controller_service;
#[cfg(target_os = "android")]
mod framework_dispatch;
mod local_services;
mod check_ops_delegate;
mod environment;
mod sampling_history;
mod legacy_bridge;
mod live_settings;
mod system_server;

pub use app_ops_policy::{
    AppOpsPolicyActivityRecognizerService,
    AppOpsPolicyBroadcastSource, AppOpsPolicyLocationSource, AppOpsPolicyPackageSource,
    AppOpsPolicyProductConfigurationSource, AppOpsPolicyRoleSource,
    AppOpsPolicySystemFeature, AppOpsPolicyVoiceSource,
    NativeAppOpsPolicyDependencies,
};
pub use check_ops_delegate::{
    AppOpsCheckOpsDelegate, AppOpsCheckOpsDelegateNext, AppOpsDelegateAttributionSource,
    AppOpsDelegateAudioCheckRequest, AppOpsDelegateCheckRequest,
    AppOpsDelegateFinishRequest, AppOpsDelegateNoteRequest,
    AppOpsDelegateProxyFinishRequest, AppOpsDelegateProxyNoteRequest,
    AppOpsDelegateProxyStartRequest, AppOpsDelegateStartRequest, AppOpsDelegateTarget,
};
use check_ops_delegate::{AppOpsCheckOpsDispatcher, AppOpsCheckOpsTerminal};
pub use environment::{
    AppOpsManagementDevicePolicySource,
    AppOpsManagementStorageSource,
    NativeAppOpsManagementActivityManagerSource, NativeAppOpsManagementDependencies,
    NativeAppOpsPackageBootInventory, NativeAppOpsPermissionSource, NativeAppOpsManagementPermissionSource,
    NativeAppOpsProductionEnvironment,
};
pub(crate) use environment::{
    NativeAppOpsManagementEnvironment, NativeAppOpsRuntimeSamplingEnvironment,
};
pub use live_settings::NativeAppOpsLiveSettingsSource;
pub use crate::native_appops_runtime::AppOpsBinderError;
pub use system_server::{
    AppOpsAccountModeObserver, AppOpsAccountModeRegistration,
    AppOpsExactAlarmObserver, AppOpsExactAlarmRegistration,
    AppOpsPermissionPolicyOp, AppOpsRunAnyInBackgroundObserver,
    AppOpsRunAnyInBackgroundRegistration,
    AppStateTrackerAppOpsFailure,
    NativeAppOpsAccountProjection,
    NativeAppOpsAlarmProjection,
    NativeAppOpsAppStateTrackerProjection,
    NativeAppOpsOwner, NativeAppOpsPackageAdapter,
    NativeAppOpsPermissionPolicyProjection,
    NativeAppOpsPolicyAttachment, NativeAppOpsSettingsProviderProjection,
    NativeStorageStatsAppOpsSource,
    NativeAppOpsSystemServerDependencies,
    NativeAppOpsPublication, NativeCrossProfileAppsAppOpsSource,
};

use binder::binder_impl::Binder as RawBinder;
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, Strong,
};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use crate::native_appops_runtime::{
    AppOpsActiveChanged, AppOpsActiveWatcherCallback, AppOpsAsyncNotedCallback,
    AppOpsAsyncNotedOp, AppOpsBinderAuthority, AppOpsBinderCaller,
    AppOpsBinderProxyRequest, AppOpsBinderResult, AppOpsBinderTarget, AppOpsHistoricalAccess,
    AppOpsHistoricalQuery, AppOpsHistoricalQueryCallback, AppOpsHistoricalQueryDispatcher,
    AppOpsHistoricalQueryResult, AppOpsModeWatcherCallback, AppOpsNoted,
    AppOpsNotedWatcherCallback, AppOpsPackageOpsSnapshot, AppOpsPackageTags, AppOpsPendingWrites,
    AppOpsRuntimeAccessMessage, AppOpsSamplingConfig, AppOpsStarted, AppOpsStartedWatcherCallback,
    HISTORY_FLAG_GET_ATTRIBUTION_CHAINS,
};
use crate::native_activity_manager_runtime::broadcast_policy::BroadcastPolicyAppOpsSource;
use crate::native_activity_manager_runtime::app_profiler::{
    ActivityManagerCameraAppOpsSource, CameraActiveUids};
use crate::native_activity_manager_runtime::services::ServiceAppOpsSource;
use crate::native_activity_manager_service::ActivityManagerUsageStatsSource;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsActiveCallback::{
    BnNativeAppOpsActiveCallback, INativeAppOpsActiveCallback};
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsAsyncNotedCallback::INativeAppOpsAsyncNotedCallback;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsModeCallback::INativeAppOpsModeCallback;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsNotedCallback::INativeAppOpsNotedCallback;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsStartedCallback::INativeAppOpsStartedCallback;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeHistoricalOpsCallback::INativeHistoricalOpsCallback;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOps::{
    BnNativeAppOps, INativeAppOps,
};
pub use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpResult::NativeAppOpResult as AidlResult;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpSamplingConfig::NativeAppOpSamplingConfig as AidlSamplingConfig;
pub use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpTarget::NativeAppOpTarget as AidlTarget;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpEntry::NativeAppOpEntry as AidlOpEntry;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpEvent::NativeAppOpEvent as AidlOpEvent;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpProxyInfo::NativeAppOpProxyInfo as AidlProxyInfo;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAsyncNotedAppOp::NativeAsyncNotedAppOp as AidlAsyncNotedOp;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAttributedAppOp::NativeAttributedAppOp as AidlAttributedOp;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeHistoricalAggregateEntry::NativeHistoricalAggregateEntry as AidlHistoricalAggregateEntry;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeHistoricalDiscreteAccess::NativeHistoricalDiscreteAccess as AidlHistoricalDiscreteAccess;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeHistoricalDiscreteProxy::NativeHistoricalDiscreteProxy as AidlHistoricalDiscreteProxy;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeHistoricalDiscreteState::NativeHistoricalDiscreteState as AidlHistoricalDiscreteState;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeHistoricalOpsRequest::NativeHistoricalOpsRequest as AidlHistoricalRequest;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeHistoricalOps::NativeHistoricalOps as AidlHistoricalOps;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeHistoricalOpsResult::NativeHistoricalOpsResult as AidlHistoricalResult;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativePackageAppOps::NativePackageAppOps as AidlPackageOps;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativePackageTags::NativePackageTags as AidlPackageTags;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeRuntimeAppOpAccessMessage::NativeRuntimeAppOpAccessMessage as AidlRuntimeAccessMessage;
use crate::native_appops_state::{
    AppOpsHistoricalFilter, AppOpsHistoricalOps, MODE_ALLOWED, MODE_ERRORED, MODE_FOREGROUND,
    NUM_OPS, OP_FLAGS_ALL, PER_USER_RANGE,
};
use native_framework::native_binder_process::BinderTransactionContext;
use std::collections::{BTreeMap, BTreeSet};
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

const ROOT_UID: u32 = 0;
const SYSTEM_APP_ID: u32 = 1_000;
const INVALID_PID: i32 = -1;
const UNKNOWN_CLIENT_ID: u64 = 0;
const OP_GET_USAGE_STATS: u32 = 43;
const OP_INSTANT_APP_START_FOREGROUND: i32 = 68;
const OP_START_FOREGROUND: i32 = 76;
const USER_ALL: i32 = -1;

/// Existing Android service-manager name retained by the Native AppOps authority.
pub const APP_OPS_SERVICE_NAME: &str = "appops";

/// Permission-owner view of Android's registered `AttributionSource` identities.
///
/// The implementation must compare the token with the complete two-node source, matching
/// `PermissionManagerService.AttributionSourceRegistry`, rather than trusting token presence.
pub trait AppOpsAttributionTrustEnvironment: Send + Sync {
    /// Returns whether the first token is registered for this exact recursive source chain.
    fn is_registered_attribution_source(
        &self,
        attribution_source: &AttributionSourceState,
    ) -> binder::Result<bool>;
}

/// Original AttributionSource client, retaining the service's Context instead of a private
/// Permission endpoint acquired before AppOps construction.
pub struct PermissionAttributionTrustClient {
    context: native_framework::native_context_abi::ContextAttributionTrust,
}

impl PermissionAttributionTrustClient {
    /// No PermissionManager lookup or registry access occurs here.
    pub fn new(context: native_framework::native_context_abi::ContextAttributionTrust) -> Self {
        Self { context }
    }
}

impl AppOpsAttributionTrustEnvironment for PermissionAttributionTrustClient {
    fn is_registered_attribution_source(
        &self,
        attribution_source: &AttributionSourceState,
    ) -> binder::Result<bool> {
        native_framework::native_attribution_source_client::is_trusted(attribution_source, &self.context)
    }
}

struct ClientRegistration {
    id: u64,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
}

struct RestrictionTokenRegistration {
    id: u64,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
    active: bool,
}

struct GlobalRestrictionTokenRegistration {
    id: u64,
    binder: SpIBinder,
    death_recipient: native_framework::native_binder_death::BinderDeathRecipient,
}

#[derive(Default)]
struct GlobalRestrictionTokenRegistry {
    next_id: u64,
    registrations: Vec<GlobalRestrictionTokenRegistration>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WatcherKind {
    Mode,
    Active,
    Started,
    Noted,
    AsyncNoted,
}

struct WatcherRegistration {
    id: u64,
    binder: SpIBinder,
    death_recipient: Option<DeathRecipient>,
    async_keys: BTreeSet<(u32, String)>,
}

// Process-local owner observers use the upper half of the same AppOps mode-watcher identity
// space. Binder mode registrations remain in the lower half, so both terminate in one
// ModeWatchers registry without an Integration-owned identity map or collision-prone
// caller-supplied IDs. Other watcher kinds retain their complete independent identity spaces.
pub(crate) const OWNER_LOCAL_WATCHER_ID_START: u64 = 1_u64 << 63;

#[derive(Default)]
struct WatcherRegistry {
    next_id: u64,
    registrations: Vec<WatcherRegistration>,
}

#[derive(Default)]
struct WatcherRegistries {
    mode: WatcherRegistry,
    active: WatcherRegistry,
    started: WatcherRegistry,
    noted: WatcherRegistry,
    async_noted: WatcherRegistry,
}

impl WatcherRegistries {
    fn registry_mut(&mut self, kind: WatcherKind) -> &mut WatcherRegistry {
        match kind {
            WatcherKind::Mode => &mut self.mode,
            WatcherKind::Active => &mut self.active,
            WatcherKind::Started => &mut self.started,
            WatcherKind::Noted => &mut self.noted,
            WatcherKind::AsyncNoted => &mut self.async_noted,
        }
    }
}

#[derive(Default)]
struct ClientRegistry {
    next_id: u64,
    registrations: Vec<ClientRegistration>,
}

#[derive(Default)]
struct RestrictionTokenRegistry {
    next_id: u64,
    registrations: Vec<RestrictionTokenRegistration>,
}

struct NativeAppOpsServiceInner {
    package_manager_internal: Mutex<Option<native_package_manager_internal_client::PackageManagerInternal>>,
    authority: Arc<AppOpsBinderAuthority>,
    attribution_trust: Arc<dyn AppOpsAttributionTrustEnvironment>,
    check_ops: AppOpsCheckOpsDispatcher,
    historical_queries: Option<Arc<AppOpsHistoricalQueryDispatcher>>,
    service_pid: i32,
    clients: Mutex<ClientRegistry>,
    watchers: Mutex<WatcherRegistries>,
    restriction_tokens: Mutex<RestrictionTokenRegistry>,
    global_restriction_tokens: Mutex<GlobalRestrictionTokenRegistry>,
    checking_state_upgraded: AtomicBool,
    system_ready: AtomicBool,
}

struct BinderHistoricalQueryCallback {
    callback: Strong<dyn INativeHistoricalOpsCallback>,
}

struct BinderModeWatcherCallback {
    callback: Strong<dyn INativeAppOpsModeCallback>,
}

impl AppOpsModeWatcherCallback for BinderModeWatcherCallback {
    fn op_changed(&self, op: u32, uid: i32, package_name: Option<&str>) -> binder::Result<()> {
        // Java's local IAppOpsCallback.Stub is invoked directly on the AppOps handler.
        // Per-link-unit Rust AIDL classes need the same local-interface projection;
        // only a genuinely remote callback takes the oneway Binder transport.
        if let Some(result) = binder_local::notify_mode_local(&self.callback.as_binder(),
            op as i32, uid, package_name) {
            return result;
        }
        self.callback
            .r#opChanged(op as i32, uid, package_name)
    }
}

struct BinderActiveWatcherCallback {
    callback: Strong<dyn INativeAppOpsActiveCallback>,
}

impl AppOpsActiveWatcherCallback for BinderActiveWatcherCallback {
    fn op_active_changed(&self, event: AppOpsActiveChanged) -> Result<(), String> {
        self.callback
            .r#opActiveChanged(
                signed_callback_value(event.code, "operation")?,
                signed_callback_value(event.uid, "UID")?,
                &event.package_name,
                event.attribution_tag.as_deref(),
                event.active,
                event.attribution_flags as i32,
                event.attribution_chain_id,
            )
            .map_err(|error| format!("active AppOps callback failed: {error:?}"))
    }
}

fn watcher_validation(message: String) -> native_framework::native_handler_runtime::CallbackFailure {
    native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
// Local listener and locally resolved Binder callbacks share the exception transfer, not
// their catch policy. Never erase producer operations while handing an exception to Handler.
fn callback_failure(error: Status) -> native_framework::native_handler_runtime::CallbackFailure {
    match native_framework::native_binder_death::proxy::into_uncaught_exception(error) {
        Ok(original) => unsafe {
            native_framework::native_handler_runtime::CallbackFailure::from_uncaught(original)
        },
        Err(incomplete) => native_framework::native_handler_runtime::CallbackFailure::new(incomplete),
    }
}
fn finish_operation_callback(result: binder::Result<()>) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    match result {
        Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
        result => result.map_err(callback_failure),
    }
}

struct BinderStartedWatcherCallback {
    callback: Strong<dyn INativeAppOpsStartedCallback>,
}

impl AppOpsStartedWatcherCallback for BinderStartedWatcherCallback {
    fn op_started(&self, event: AppOpsStarted) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let view = native_framework::native_appops_raw_abi::WatchEvent {
            code: signed_callback_value(event.code, "operation").map_err(watcher_validation)?, uid: signed_callback_value(event.uid, "UID").map_err(watcher_validation)?,
            package: event.package_name.as_ptr(), package_len: event.package_name.len(),
            attribution: event.attribution_tag.as_ref().map_or(std::ptr::null(), |tag| tag.as_ptr()),
            attribution_len: event.attribution_tag.as_ref().map_or(0, String::len), has_attribution: event.attribution_tag.is_some(),
            flags: event.flags as i32, mode: event.result, started_type: event.started_type,
            attribution_flags: event.attribution_flags as i32, attribution_chain_id: event.attribution_chain_id,
            op_name: std::ptr::null(), op_name_len: 0,
        };
        if let Some(result) = binder_local::notify_local(&self.callback.as_binder(), &view, true) {
            return finish_operation_callback(result);
        }
        let result = self.callback
            .r#opStarted(
                signed_callback_value(event.code, "operation").map_err(watcher_validation)?,
                signed_callback_value(event.uid, "UID").map_err(watcher_validation)?,
                &event.package_name,
                event.attribution_tag.as_deref(),
                event.flags as i32,
                event.result,
                event.started_type,
                event.attribution_flags as i32,
                event.attribution_chain_id,
            );
        finish_operation_callback(result)
    }
}

struct BinderNotedWatcherCallback {
    callback: Strong<dyn INativeAppOpsNotedCallback>,
}

impl AppOpsNotedWatcherCallback for BinderNotedWatcherCallback {
    fn op_noted(&self, event: AppOpsNoted) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let view = native_framework::native_appops_raw_abi::WatchEvent {
            code: signed_callback_value(event.code, "operation").map_err(watcher_validation)?, uid: signed_callback_value(event.uid, "UID").map_err(watcher_validation)?,
            package: event.package_name.as_ptr(), package_len: event.package_name.len(),
            attribution: event.attribution_tag.as_ref().map_or(std::ptr::null(), |tag| tag.as_ptr()),
            attribution_len: event.attribution_tag.as_ref().map_or(0, String::len), has_attribution: event.attribution_tag.is_some(),
            flags: event.flags as i32, mode: event.result, started_type: 0,
            attribution_flags: 0, attribution_chain_id: 0, op_name: std::ptr::null(), op_name_len: 0,
        };
        if let Some(result) = binder_local::notify_local(&self.callback.as_binder(), &view, false) {
            return finish_operation_callback(result);
        }
        let result = self.callback
            .r#opNoted(
                signed_callback_value(event.code, "operation").map_err(watcher_validation)?,
                signed_callback_value(event.uid, "UID").map_err(watcher_validation)?,
                &event.package_name,
                event.attribution_tag.as_deref(),
                event.flags as i32,
                event.result,
            );
        finish_operation_callback(result)
    }
}

struct BinderAsyncNotedCallback {
    callback: Strong<dyn INativeAppOpsAsyncNotedCallback>,
}

impl AppOpsAsyncNotedCallback for BinderAsyncNotedCallback {
    fn op_noted(&self, operation: &AppOpsAsyncNotedOp) -> Result<(), String> {
        self.callback
            .r#opNoted(&aidl_async_noted_op(operation)?)
            .map_err(|error| format!("async-noted AppOps callback failed: {error:?}"))
    }
}

impl AppOpsHistoricalQueryCallback for BinderHistoricalQueryCallback {
    fn on_historical_ops(&self, result: Option<AppOpsHistoricalQueryResult>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let result = result.map(aidl_historical_result).transpose().map_err(watcher_validation)?;
        // This Binder entry carries the parceled RemoteCallback representation. Its sendResult
        // catches RemoteException only, even when asInterface resolves its Binder locally.
        // A direct Framework listener must use its own local adapter, not this wrapper.
        finish_operation_callback(self.callback.r#onHistoricalOps(result.as_ref()))
    }
}

impl NativeAppOpsServiceInner {
    fn register_client(inner: &Arc<Self>, client_token: &SpIBinder) -> Result<u64, String> {
        let mut clients = inner
            .clients
            .lock()
            .map_err(|_| "AppOps Binder client registry lock poisoned".to_owned())?;
        if let Some(registration) = clients
            .registrations
            .iter()
            .find(|registration| registration.binder == *client_token)
        {
            return Ok(registration.id);
        }

        clients.next_id = clients
            .next_id
            .checked_add(1)
            .ok_or_else(|| "AppOps Binder client identity exhausted".to_owned())?;
        let id = clients.next_id;
        let mut binder = client_token.clone();
        let death_recipient = if binder.is_remote() {
            let weak: Weak<Self> = Arc::downgrade(inner);
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.authority.client_died(id);
                    if let Ok(mut clients) = inner.clients.lock() {
                        clients
                            .registrations
                            .retain(|registration| registration.id != id);
                    }
                }
            });
            binder
                .link_to_death(&mut recipient)
                .map_err(|error| format!("AppOps client linkToDeath failed: {error:?}"))?;
            Some(recipient)
        } else {
            // Local Binder objects cannot outlive this process; libbinder rejects linkToDeath.
            None
        };
        clients.registrations.push(ClientRegistration {
            id,
            binder,
            death_recipient,
        });
        Ok(id)
    }

    fn client_id(&self, client_token: &SpIBinder) -> Result<Option<u64>, String> {
        Ok(self
            .clients
            .lock()
            .map_err(|_| "AppOps Binder client registry lock poisoned".to_owned())?
            .registrations
            .iter()
            .find(|registration| registration.binder == *client_token)
            .map(|registration| registration.id))
    }

    fn release_if_inactive(&self, client_id: u64) -> Result<(), String> {
        if client_id == UNKNOWN_CLIENT_ID {
            return Ok(());
        }
        let registration = self
            .authority
            .with_inactive_client(client_id, || {
                let mut clients = self
                    .clients
                    .lock()
                    .map_err(|_| "AppOps Binder client registry lock poisoned".to_owned())?;
                Ok::<_, String>(
                    clients
                        .registrations
                        .iter()
                        .position(|registration| registration.id == client_id)
                        .map(|index| clients.registrations.remove(index)),
                )
            })
            .transpose()?
            .flatten();
        if let Some(mut registration) = registration {
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
        Ok(())
    }

    fn release_all_inactive_clients(&self) -> Result<(), String> {
        let client_ids = self
            .clients
            .lock()
            .map_err(|_| "AppOps Binder client registry lock poisoned".to_owned())?
            .registrations
            .iter()
            .map(|registration| registration.id)
            .collect::<Vec<_>>();
        for client_id in client_ids {
            self.release_if_inactive(client_id)?;
        }
        Ok(())
    }

    fn apply_user_restriction<F>(
        inner: &Arc<Self>,
        token: &SpIBinder,
        apply: F,
    ) -> Result<(), Status>
    where
        F: FnOnce(u64) -> Result<(), Status>,
    {
        let mut tokens = inner
            .restriction_tokens
            .lock()
            .map_err(|_| illegal_state("AppOps restriction-token registry lock poisoned"))?;
        let existing = tokens
            .registrations
            .iter()
            .position(|registration| registration.binder == *token);
        let index = if let Some(index) = existing {
            if !tokens.registrations[index].active {
                let id = tokens.registrations[index].id;
                let mut binder = tokens.registrations[index].binder.clone();
                let death_recipient = if binder.is_remote() {
                    let weak: Weak<Self> = Arc::downgrade(inner);
                    let mut recipient = DeathRecipient::new(move || {
                        if let Some(inner) = weak.upgrade() {
                            inner.restriction_token_died(id);
                        }
                    });
                    if binder.link_to_death(&mut recipient).is_err() {
                        return Ok(());
                    }
                    Some(recipient)
                } else {
                    None
                };
                tokens.registrations[index].death_recipient = death_recipient;
                tokens.registrations[index].active = true;
            }
            index
        } else {
            tokens.next_id = tokens
                .next_id
                .checked_add(1)
                .ok_or_else(|| illegal_state("AppOps restriction-token identity exhausted"))?;
            let id = tokens.next_id;
            let mut binder = token.clone();
            let death_recipient = if binder.is_remote() {
                let weak: Weak<Self> = Arc::downgrade(inner);
                let mut recipient = DeathRecipient::new(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.restriction_token_died(id);
                    }
                });
                if binder.link_to_death(&mut recipient).is_err() {
                    // `ClientUserRestrictionState` construction catches RemoteException and the
                    // Binder transaction returns normally without installing restriction state.
                    return Ok(());
                }
                Some(recipient)
            } else {
                None
            };
            tokens.registrations.push(RestrictionTokenRegistration {
                id,
                binder,
                death_recipient,
                active: true,
            });
            tokens.registrations.len() - 1
        };

        let id = tokens.registrations[index].id;
        apply(id)?;
        if inner.authority.has_user_restrictions(id) {
            return Ok(());
        }

        tokens.registrations[index].active = false;
        let death_recipient = tokens.registrations[index].death_recipient.take();
        let binder = tokens.registrations[index].binder.clone();
        if !inner.authority.has_user_restriction_storage(id) {
            tokens.registrations.remove(index);
        }
        drop(tokens);
        if let Some(mut recipient) = death_recipient {
            let mut binder = binder;
            let _ = binder.unlink_to_death(&mut recipient);
        }
        Ok(())
    }

    fn restriction_token_died(&self, id: u64) {
        let registration = self
            .restriction_tokens
            .lock()
            .map(|mut tokens| {
                let index = tokens
                    .registrations
                    .iter()
                    .position(|registration| registration.id == id && registration.active)?;
                self.authority.user_restriction_token_died(id);
                Some(tokens.registrations.remove(index))
            })
            .unwrap_or(None);
        if let Some(mut registration) = registration {
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
    }

    fn apply_global_restriction(
        inner: &Arc<Self>,
        token: &SpIBinder,
        code: u32,
        restricted: bool,
    ) -> native_framework::native_binder_death::DeathCallbackResult {
        let monitor = inner.authority.service_monitor();
        let _guard = monitor.enter();
        let mut tokens = inner
            .global_restriction_tokens
            .lock()
            .map_err(|_| "AppOps global-restriction token registry lock poisoned".to_owned())?;
        let existing = tokens
            .registrations
            .iter()
            .position(|registration| registration.binder == *token);
        let index = if let Some(index) = existing {
            index
        } else {
            tokens.next_id = tokens
                .next_id
                .checked_add(1)
                .ok_or_else(|| "AppOps global-restriction token identity exhausted".to_owned())?;
            let id = tokens.next_id;
            let binder = token.clone();
            let weak: Weak<Self> = Arc::downgrade(inner);
            let death_recipient = native_framework::native_binder_death::BinderDeathRecipient::new(move |_| {
                match weak.upgrade() {
                    Some(inner) => inner.global_restriction_token_died(id),
                    None => Ok(()),
                }
            });
            if let Err(error) = death_recipient.link(&binder) {
                // ClientGlobalRestrictionState catches ONLY RemoteException. Retain raw
                // Framework status/classification; NDK pruning and catch-all success differ.
                if error.is_remote_failure() { return Ok(()); }
                return Err(error.original_link_exception_status().into());
            }
            tokens
                .registrations
                .push(GlobalRestrictionTokenRegistration {
                    id,
                    binder,
                    death_recipient,
                });
            tokens.registrations.len() - 1
        };

        let id = tokens.registrations[index].id;
        inner
            .authority
            .set_global_restriction(code, restricted, id)
            .map_err(|error| error.to_string())?;
        if inner.authority.has_global_restrictions(id) {
            return Ok(());
        }

        let registration = tokens.registrations.remove(index);
        drop(tokens);
        registration.death_recipient.unlink(&registration.binder)
            .map_err(|error| error.unlink_exception_status())?;
        Ok(())
    }

    fn global_restriction_token_died(&self, id: u64) -> native_framework::native_binder_death::DeathCallbackResult {
        // ClientGlobalRestrictionState.binderDied has no AppOpsService monitor.
        let registration = self
            .global_restriction_tokens
            .lock()
            .map(|mut tokens| {
                let index = tokens
                    .registrations
                    .iter()
                    .position(|registration| registration.id == id)?;
                self.authority.global_restriction_token_died(id);
                Some(tokens.registrations.remove(index))
            })
            .unwrap_or(None);
        if let Some(registration) = registration {
            registration.death_recipient.unlink(&registration.binder)
                .map_err(|error| error.unlink_exception_status())?;
        }
        Ok(())
    }

    fn remove_user(&self, caller: AppOpsBinderCaller, user_handle: i32) -> Result<(), Status> {
        self.remove_user_with(|token_ids| {
            self.authority
                .remove_user(caller, user_handle, token_ids)
                .map_err(authority_status)
        })
        .map(|_| ())
    }

    fn user_removed(&self, user_handle: i32) -> Result<bool, String> {
        self.remove_user_with(|token_ids| {
            self.authority
                .user_removed(user_handle, token_ids)
                .map_err(|error| illegal_state(error.to_string()))
        })
        .map_err(|status| format!("AppOps user-removal lifecycle failed: {status:?}"))
    }

    fn remove_user_with<T, F>(&self, remove: F) -> Result<T, Status>
    where
        F: FnOnce(&[u64]) -> Result<T, Status>,
    {
        let tokens = self
            .restriction_tokens
            .lock()
            .map_err(|_| illegal_state("AppOps restriction-token registry lock poisoned"))?;
        let token_ids = tokens
            .registrations
            .iter()
            .rev()
            .filter_map(|registration| registration.active.then_some(registration.id))
            .collect::<Vec<_>>();
        let result = remove(&token_ids)?;
        drop(tokens);
        self.release_all_inactive_clients().map_err(illegal_state)?;
        Ok(result)
    }

    fn register_watcher<F>(
        inner: &Arc<Self>,
        kind: WatcherKind,
        callback_binder: &SpIBinder,
        async_key: Option<(u32, String)>,
        reject_link_failure: bool,
        install: F,
    ) -> Result<Option<u64>, Status>
    where
        F: FnOnce(u64) -> Result<(), Status>,
    {
        let mut watchers = inner
            .watchers
            .lock()
            .map_err(|_| illegal_state("AppOps Binder watcher registry lock poisoned"))?;
        let registry = watchers.registry_mut(kind);
        if let Some(registration) = registry
            .registrations
            .iter_mut()
            .find(|registration| registration.binder == *callback_binder)
        {
            install(registration.id)?;
            if let Some(key) = async_key {
                registration.async_keys.insert(key);
            }
            return Ok(Some(registration.id));
        }

        registry.next_id = registry
            .next_id
            .checked_add(1)
            .ok_or_else(|| illegal_state("AppOps Binder watcher identity exhausted"))?;
        if kind == WatcherKind::Mode && registry.next_id >= OWNER_LOCAL_WATCHER_ID_START {
            return Err(illegal_state("AppOps Binder watcher identity exhausted"));
        }
        let id = registry.next_id;
        let mut binder = callback_binder.clone();
        let death_recipient = if binder.is_remote() {
            let weak: Weak<Self> = Arc::downgrade(inner);
            let mut recipient = DeathRecipient::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.watcher_died(kind, id);
                }
            });
            match binder.link_to_death(&mut recipient) {
                Ok(()) => Some(recipient),
                Err(_) if reject_link_failure => return Ok(None),
                // Mode/active/started/noted callback constructors ignore RemoteException and
                // still install the callback. Async-noted uses RemoteCallbackList and rejects it.
                Err(_) => None,
            }
        } else {
            // Java local Binder linkToDeath is effectively successful; native libbinder rejects
            // it because local objects share this process lifetime.
            None
        };

        if let Err(error) = install(id) {
            if let Some(mut recipient) = death_recipient {
                let _ = binder.unlink_to_death(&mut recipient);
            }
            return Err(error);
        }
        let mut async_keys = BTreeSet::new();
        if let Some(key) = async_key {
            async_keys.insert(key);
        }
        registry.registrations.push(WatcherRegistration {
            id,
            binder,
            death_recipient,
            async_keys,
        });
        Ok(Some(id))
    }

    fn stop_registered_watcher<F>(
        &self,
        kind: WatcherKind,
        callback_binder: &SpIBinder,
        stop: F,
    ) -> Result<(), Status>
    where
        F: FnOnce(u64),
    {
        let registration = {
            let mut watchers = self
                .watchers
                .lock()
                .map_err(|_| illegal_state("AppOps Binder watcher registry lock poisoned"))?;
            let registry = watchers.registry_mut(kind);
            let Some(index) = registry
                .registrations
                .iter()
                .position(|registration| registration.binder == *callback_binder)
            else {
                return Ok(());
            };
            let id = registry.registrations[index].id;
            stop(id);
            registry.registrations.remove(index)
        };
        unlink_watcher_registration(registration);
        Ok(())
    }

    fn stop_async_watcher(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
        callback_binder: &SpIBinder,
    ) -> Result<(), Status> {
        let registration = {
            let mut watchers = self
                .watchers
                .lock()
                .map_err(|_| illegal_state("AppOps Binder watcher registry lock poisoned"))?;
            let registry = watchers.registry_mut(WatcherKind::AsyncNoted);
            let Some(index) = registry
                .registrations
                .iter()
                .position(|registration| registration.binder == *callback_binder)
            else {
                return Ok(());
            };
            let id = registry.registrations[index].id;
            let removed = self
                .authority
                .stop_watching_async_noted_after_package_verification(caller, package_name, id);
            if !removed {
                return Ok(());
            }
            registry.registrations[index]
                .async_keys
                .remove(&(caller.uid, package_name.to_owned()));
            if registry.registrations[index].async_keys.is_empty() {
                Some(registry.registrations.remove(index))
            } else {
                None
            }
        };
        if let Some(registration) = registration {
            unlink_watcher_registration(registration);
        }
        Ok(())
    }

    fn watcher_died(&self, kind: WatcherKind, id: u64) {
        let removed = self
            .watchers
            .lock()
            .map(|mut watchers| {
                let registry = watchers.registry_mut(kind);
                registry
                    .registrations
                    .iter()
                    .position(|registration| registration.id == id)
                    .map(|index| registry.registrations.remove(index))
            })
            .unwrap_or(None);
        if removed.is_none() {
            return;
        }
        self.stop_watcher_after_death(kind, id);
    }

    fn stop_watcher_after_death(&self, kind: WatcherKind, id: u64) {
        match kind {
            WatcherKind::Mode => {
                self.authority.stop_watching_mode(id);
            }
            WatcherKind::Active => {
                self.authority.stop_watching_active(id);
            }
            WatcherKind::Started => {
                self.authority.stop_watching_started(id);
            }
            WatcherKind::Noted => {
                self.authority.stop_watching_noted(id);
            }
            WatcherKind::AsyncNoted => {
                self.authority.async_noted_callback_died(id);
            }
        }
    }
}

fn unlink_watcher_registration(mut registration: WatcherRegistration) {
    if let Some(mut recipient) = registration.death_recipient.take() {
        let _ = registration.binder.unlink_to_death(&mut recipient);
    }
}

impl Drop for NativeAppOpsServiceInner {
    fn drop(&mut self) {
        let watcher_registrations = {
            let watchers = self
                .watchers
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut registrations = Vec::new();
            for kind in [
                WatcherKind::Mode,
                WatcherKind::Active,
                WatcherKind::Started,
                WatcherKind::Noted,
                WatcherKind::AsyncNoted,
            ] {
                registrations.extend(
                    std::mem::take(&mut watchers.registry_mut(kind).registrations)
                        .into_iter()
                        .map(|registration| (kind, registration)),
                );
            }
            registrations
        };
        for (kind, registration) in watcher_registrations {
            self.stop_watcher_after_death(kind, registration.id);
            unlink_watcher_registration(registration);
        }

        let global_restriction_tokens = self
            .global_restriction_tokens
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registrations = std::mem::take(&mut global_restriction_tokens.registrations);
        for registration in registrations {
            self.authority
                .global_restriction_token_died(registration.id);
            let _ = registration.death_recipient.unlink(&registration.binder);
        }

        let restriction_tokens = self
            .restriction_tokens
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registrations = std::mem::take(&mut restriction_tokens.registrations);
        for mut registration in registrations {
            self.authority.user_restriction_token_died(registration.id);
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }

        let clients = self
            .clients
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let registrations = std::mem::take(&mut clients.registrations);
        for mut registration in registrations {
            self.authority.client_died(registration.id);
            if let Some(mut recipient) = registration.death_recipient.take() {
                let _ = registration.binder.unlink_to_death(&mut recipient);
            }
        }
    }
}

/// Synchronous owner Binder service for Native Framework and Native system applications.
#[derive(Clone)]
pub(crate) struct NativeAppOpsService {
    inner: Arc<NativeAppOpsServiceInner>,
}

/// Process-local AppOps projection used by ActivityManager's PACKAGE_USAGE_STATS gate.
///
/// AMS supplies the already captured Binder UID/PID. This adapter deliberately does not sample
/// ambient identity a second time and shares the one AppOps authority with the Binder service.
pub struct ActivityManagerUsageStatsAppOpsSource {
    service: NativeAppOpsService,
}

impl ActivityManagerUsageStatsAppOpsSource {
    /// Attaches AMS to the already composed AppOps authority; creates no thread or Binder hop.
    pub(crate) fn new(service: NativeAppOpsService) -> Self {
        Self { service }
    }
}

impl ActivityManagerUsageStatsSource for ActivityManagerUsageStatsAppOpsSource {
    fn note_get_usage_stats(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        calling_package: Option<&str>,
    ) -> Result<i32, String> {
        // AMS passes its already captured caller for this process-local edge. Dispatch through
        // the immutable policy/delegate snapshot instead of sampling ambient Binder identity.
        let snapshot = self.service.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::note_operation(
            &snapshot.entry(
                AppOpsBinderCaller {
                    uid: calling_uid,
                    pid: calling_pid,
                    service_pid: self.service.inner.service_pid,
                },
                &self.service,
            ),
            AppOpsDelegateNoteRequest {
                code: i32::try_from(OP_GET_USAGE_STATS)
                    .map_err(|_| "usage-stats AppOps code exceeds signed range".to_owned())?,
                target: AppOpsDelegateTarget {
                    uid: i32::try_from(calling_uid)
                        .map_err(|_| "usage-stats UID exceeds signed range".to_owned())?,
                    package_name: calling_package.map(str::to_owned),
                    attribution_tag: None,
                },
                should_collect_async_noted_op: false,
                message: Some(String::new()),
                should_collect_message: false,
            },
        )
        .map(|result| result.r#mode)
        .map_err(|error| format!("ActivityManager usage-stats AppOps note failed: {error:?}"))
    }
}

/// Process-local ActiveServices/broadcast AppOps consumer routed through the same delegate
/// dispatcher as Binder clients.
pub struct NativeActivityManagerAppOpsSource {
    service: NativeAppOpsService,
    client_token: SpIBinder,
    camera_watcher: Mutex<Option<Strong<dyn INativeAppOpsActiveCallback>>>,
}

impl NativeActivityManagerAppOpsSource {
    pub(crate) fn new(service: NativeAppOpsService) -> Self {
        Self {
            service,
            client_token: RawBinder::new(()).as_binder(),
            camera_watcher: Mutex::new(None),
        }
    }

    fn target(
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<AidlTarget, String> {
        Ok(AidlTarget {
            r#uid: i32::try_from(uid)
                .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?,
            r#packageName: Some(package_name.to_owned()),
            r#attributionTag: attribution_tag.map(str::to_owned),
        })
    }

    fn check(&self, code: i32, uid: u32, package_name: &str) -> Result<i32, String> {
        self.service
            .r#checkOperation(code, &Self::target(uid, package_name, None)?, false)
            .map_err(activity_manager_binder_error)
    }
}

struct CameraActiveCallback(Arc<CameraActiveUids>);
impl Interface for CameraActiveCallback {}
impl INativeAppOpsActiveCallback for CameraActiveCallback {
    fn r#opActiveChanged(&self, _code: i32, uid: i32, _package_name: &str,
        _attribution_tag: Option<&str>, active: bool, _attribution_flags: i32,
        _attribution_chain_id: i32) -> binder::Result<()> {
        self.0.camera_active_changed(uid, active);
        Ok(())
    }
}

impl ActivityManagerCameraAppOpsSource for NativeActivityManagerAppOpsSource {
    fn start_watching_camera_active(&self, state: Arc<CameraActiveUids>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let callback = BnNativeAppOpsActiveCallback::new_binder(
            CameraActiveCallback(Arc::clone(&state)), BinderFeatures::default());
        self.service.r#startWatchingActive(&[26], &callback)
            .map_err(callback_failure)?;
        state.mark_registered();
        *self.camera_watcher.lock().unwrap_or_else(|error| error.into_inner()) = Some(callback);
        Ok(())
    }
}

impl ServiceAppOpsSource for NativeActivityManagerAppOpsSource {
    fn check_package(&self, uid: u32, package_name: &str) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.service
            .r#checkPackage(uid, Some(package_name))
            .map(|mode| mode == MODE_ALLOWED)
            .map_err(activity_manager_binder_error)
    }

    fn is_permission_operation_allowed(
        &self,
        permission: &str,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<bool, String> {
        let code = native_framework::native_appops_framework_client::permission_to_op_code(Some(permission))
            .map_err(activity_manager_binder_error)?;
        if code == -1 {
            return Ok(true);
        }
        let mode = self.check(code, calling_uid, calling_package)?;
        Ok(mode == MODE_ALLOWED || mode == MODE_FOREGROUND)
    }

    fn check_start_foreground(&self, uid: u32, package_name: &str) -> Result<i32, String> {
        self.check(OP_START_FOREGROUND, uid, package_name)
    }

    fn check_instant_app_start_foreground(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<i32, String> {
        self.check(OP_INSTANT_APP_START_FOREGROUND, uid, package_name)
    }

    fn start_foreground_operation(&self, uid: u32, package_name: &str) -> Result<(), String> {
        self.service
            .r#startOperation(
                &self.client_token,
                OP_START_FOREGROUND,
                &Self::target(uid, package_name, None)?,
                true,
                false,
                Some(""),
                false,
                0,
                -1,
            )
            .map(|_| ())
            .map_err(activity_manager_binder_error)
    }

    fn finish_foreground_operation(&self, uid: u32, package_name: &str) -> Result<(), String> {
        self.service
            .r#finishOperation(
                &self.client_token,
                OP_START_FOREGROUND,
                &Self::target(uid, package_name, None)?,
            )
            .map_err(activity_manager_binder_error)
    }
}

impl BroadcastPolicyAppOpsSource for NativeActivityManagerAppOpsSource {
    fn permission_to_op_code(&self, permission: &str) -> binder::Result<Option<u32>> {
        // AppOpsManager owns the shared, lazy permission mapping. In particular,
        // Health lookup failures must reach BroadcastSkipPolicy's caller.
        native_framework::native_appops_framework_client::permission_to_op_code(Some(permission))
            .map(|code| if code == -1 { None } else { Some(code as u32) })
    }

    fn note_operation(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: &str,
    ) -> Result<i32, String> {
        let code = i32::try_from(code)
            .map_err(|_| format!("AppOps operation {code} exceeds the signed Binder range"))?;
        self.service
            .r#noteOperation(
                code,
                &Self::target(uid, package_name, attribution_tag)?,
                false,
                Some(message),
                false,
            )
            .map(|result| result.r#mode)
            .map_err(activity_manager_binder_error)
    }

    fn check_operation(&self, code: u32, uid: u32, package_name: &str) -> Result<i32, String> {
        let code = i32::try_from(code)
            .map_err(|_| format!("AppOps operation {code} exceeds the signed Binder range"))?;
        self.check(code, uid, package_name)
    }
}

impl NativeAppOpsService {
    /// Test-only partial service around an owner fixture.
    #[cfg(test)]
    fn new(
        authority: AppOpsBinderAuthority,
        attribution_trust: Arc<dyn AppOpsAttributionTrustEnvironment>,
    ) -> Result<Self, String> {
        Self::new_internal(Arc::new(authority), attribution_trust, None, None)
    }

    fn new_internal(
        authority: Arc<AppOpsBinderAuthority>,
        attribution_trust: Arc<dyn AppOpsAttributionTrustEnvironment>,
        check_ops_policy: Option<Arc<dyn AppOpsCheckOpsDelegate>>,
        historical_queries: Option<Arc<AppOpsHistoricalQueryDispatcher>>,
    ) -> Result<Self, String> {
        let service_pid = i32::try_from(process::id())
            .map_err(|_| "Native AppOps host PID is outside Android range".to_owned())?;
        Ok(Self {
            inner: Arc::new(NativeAppOpsServiceInner {
                package_manager_internal: Mutex::new(None),
                authority,
                attribution_trust,
                check_ops: AppOpsCheckOpsDispatcher::new(check_ops_policy),
                historical_queries,
                service_pid,
                clients: Mutex::new(ClientRegistry::default()),
                watchers: Mutex::new(WatcherRegistries::default()),
                restriction_tokens: Mutex::new(RestrictionTokenRegistry::default()),
                global_restriction_tokens: Mutex::new(GlobalRestrictionTokenRegistry::default()),
                checking_state_upgraded: AtomicBool::new(false),
                system_ready: AtomicBool::new(false),
            }),
        })
    }

    fn typed_binder(&self) -> Strong<dyn INativeAppOps> {
        BnNativeAppOps::new_binder(self.clone(), BinderFeatures::default())
    }

    /// Installs the one API-34 `AppOpsPolicy` after ActivityManager has completed systemReady.
    ///
    /// This only changes the immutable dispatch configuration; policy lifecycle ordering stays in
    /// the system_server composition adapter.
    pub(crate) fn attach_check_ops_policy(
        &self,
        policy: Arc<dyn AppOpsCheckOpsDelegate>,
    ) -> Result<(), String> {
        self.inner.check_ops.attach_policy(policy)
    }

    /// Applies one AppOpsPolicy-owned phone-call sensor restriction to all users using the
    /// policy's stable local Binder token. This is an owner-local equivalent of
    /// `setUserRestrictionForUser(..., UserHandle.USER_ALL)` and deliberately bypasses Binder
    /// caller authorization because the policy is part of this AppOps authority.
    pub(crate) fn set_policy_user_restriction_for_all_users(
        &self,
        token: &SpIBinder,
        code: u32,
    ) -> Result<(), String> {
        let inner = self.inner.clone();
        NativeAppOpsServiceInner::apply_user_restriction(&inner, token, |token_id| {
            inner
                .authority
                .set_user_restriction_after_authorization(token_id, code, true, USER_ALL, None)
                .map(|_| ())
                .map_err(authority_status)
        })
        .map_err(|error| format!("AppOpsPolicy user restriction installation failed: {error:?}"))
    }

    /// Original restored-state scan and submission to the shared SystemServer init pool.
    pub(crate) fn recover_package_uid_states(&self) -> Result<(), String> {
        self.inner.authority.recover_package_uid_states(
            environment::appops_packages_for_uid,
            |uid, package, replaced| {
                let service = self.clone();
                let description = format!("Update app-ops uidState in case package {package} changed");
                crate::native_system_server_init_thread_pool::SystemServerInitThreadPool::submit(
                    description, move || {
                        let action = if replaced { "android.intent.action.PACKAGE_REPLACED" }
                            else { "android.intent.action.PACKAGE_REMOVED" };
                        // Uri.fromParts("package", pkg, null).getEncodedSchemeSpecificPart().
                        // Both intermediates are immutable; retain the original shared encoder.
                        let encoded = native_framework::native_uri_encode::encode(&package, false);
                        service.package_update_received(action, &encoded, uid)
                            .map(|_| ()).map_err(Into::into)
                    }).map(|_| ()).map_err(|error| error.to_string())
            })
    }

    pub(crate) fn package_manager_internal(&self)
        -> Result<native_package_manager_internal_client::PackageManagerInternal, String> {
        let cached = self.inner.package_manager_internal.lock()
            .map_err(|_| "AppOps PackageManagerInternal field poisoned".to_owned())?.clone();
        Ok(match cached {
            Some(manager) => manager,
            None => {
                let manager = native_package_manager_internal_client::PackageManagerInternal::get()
                    .ok_or_else(|| "PackageManagerInternal not loaded".to_owned())?;
                *self.inner.package_manager_internal.lock()
                    .map_err(|_| "AppOps PackageManagerInternal field poisoned".to_owned())? = Some(manager.clone());
                manager
            }
        })
    }

    /// Original PackageList observer mutation; all users share one AppOps monitor entry.
    pub(crate) fn package_list_changed(&self, added: bool, name: &str, app_id: i32,
        users: &[u32], sampling_target: bool) -> Result<(), String> {
        self.inner.authority.package_observer_update(|| {
            if added && sampling_target { self.sampling_target_package_added(name)?; }
            for &user in users {
                let uid = native_framework::native_user_handle::get_uid(user as i32, app_id) as u32;
                if added { self.package_added(uid, name, false)?; }
                else { self.package_removed(uid, name)?; }
            }
            Ok(())
        })
    }

    /// Original package-update receiver body after Intent action/data/UID extraction.
    /// Recovery submits to this same body; ACTION_PACKAGE_REMOVED deliberately does nothing.
    pub(crate) fn package_update_received(&self, action: &str, package_name: &str, uid: u32)
        -> Result<usize, String> {
        if action != "android.intent.action.PACKAGE_REPLACED" { return Ok(0); }
        let manager = self.package_manager_internal()?;
        let Some(attributions) = manager.package_attributions(&package_name.to_utf16_vec())
            .map_err(|error| error.to_string())? else { return Ok(0); };
        let mut live = BTreeSet::from([None]);
        let mut inherited = BTreeMap::new();
        for attribution in attributions {
            live.insert(Some(attribution.tag.clone()));
            // Null is always live, hence cannot reach the receiver's migration lookup.
            for source in attribution.inherit_from.into_iter().flatten() {
                inherited.insert(source, attribution.tag.clone());
            }
        }
        self.package_replaced(uid, package_name, &live, &inherited)
    }

    /// Process-local Package observer hook for a replaced package. Inactive Binder client death
    /// registrations detached by attribution migration are unlinked before returning.
    pub(crate) fn package_replaced(
        &self,
        uid: u32,
        package_name: &str,
        live_attribution_tags: &BTreeSet<Option<String>>,
        inherit_from: &BTreeMap<String, String>,
    ) -> Result<usize, String> {
        let migrated = self
            .inner
            .authority
            .package_replaced(uid, package_name, live_attribution_tags, inherit_from)
            .map_err(|error| error.to_string())?;
        self.inner.release_all_inactive_clients()?;
        Ok(migrated)
    }

    /// Process-local Package observer hook for one user-specific package removal.
    pub(crate) fn package_removed(&self, uid: u32, package_name: &str) -> Result<usize, String> {
        let finished = self
            .inner
            .authority
            .package_removed(uid, package_name)
            .map_err(|error| error.to_string())?;
        self.inner.release_all_inactive_clients()?;
        Ok(finished)
    }

    /// Process-local ActivityManager callback for UID removal.
    pub(crate) fn uid_removed(&self, uid: u32) -> Result<bool, String> {
        let changed = self
            .inner
            .authority
            .uid_removed(uid)
            .map_err(|error| error.to_string())?;
        self.inner.release_all_inactive_clients()?;
        Ok(changed)
    }

    /// Process-local ActivityManager callback for the replacement `UID_REMOVED` branch.
    ///
    /// Keep this on the same synchronous thread as AMS' protected-broadcast preparation.  In
    /// particular, capture the live Binder identity here: `resetAllModes` first asks AMS to
    /// resolve the requested user using that identity, then performs Package lookup and the
    /// MANAGE_APP_OPS_MODES/profile-owner gate before touching AppOps state.
    pub(crate) fn reset_all_modes_from_activity_manager(
        &self,
        requested_user_id: i32,
        requested_package_name: &str,
    ) -> Result<(), String> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .reset_all_modes(
                self.caller(&transaction),
                requested_user_id,
                Some(requested_package_name),
            )
            .map_err(|error| error.to_string())?;
        self.inner.release_all_inactive_clients()
    }

    /// Trusted process-local User lifecycle hook after the User owner commits removal. This
    /// shares the Binder restriction-token registry but never fabricates Binder identity.
    pub(crate) fn user_removed(&self, user_id: u32) -> Result<bool, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        self.inner.user_removed(user_id)
    }

    /// Process-local Package observer hook for a newly installed runtime-sampling target.
    pub(crate) fn sampling_target_package_added(&self, package_name: &str) -> Result<(), String> {
        self.inner
            .authority
            .sampling_target_package_added(package_name)
            .map_err(|error| error.to_string())
    }

    /// Process-local Package observer addition for one concrete user/UID.
    pub(crate) fn package_added(
        &self,
        uid: u32,
        package_name: &str,
        is_sampling_target: bool,
    ) -> Result<bool, String> {
        self.inner
            .authority
            .package_added(uid, package_name, is_sampling_target)
            .map_err(|error| error.to_string())
    }

    /// Initializes current Package UID/package containers inside AppOps' `systemReady` edge.
    ///
    /// This is reached through the AppOps lifecycle owner in production. It intentionally
    /// has no fallback enumeration: Package owns the complete finalized boot inventory.
    pub(crate) fn initialize_package_uid_states(&self,
        inventory: impl FnOnce(&mut dyn FnMut(u32, &str)) -> Result<(), String>) -> Result<usize, String> {
        self.inner.authority.initialize_package_uid_states(inventory)
    }

    /// Runs `AppOpsCheckingServiceImpl.systemReady()` once before Package supplies the boot
    /// inventory for `AppOpsService.initializeUidStates()`.  A failed typed owner query leaves
    /// the edge retryable and does not mark an old `appops.xml` as upgraded.
    pub(crate) fn upgrade_checking_state(&self) -> Result<(), String> {
        if self.inner.checking_state_upgraded.load(Ordering::Acquire) {
            return Ok(());
        }
        self.inner
            .authority
            .upgrade_checking_state()
            .map_err(|error| error.to_string())?;
        self.inner
            .checking_state_upgraded
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Completes AppOps' own `systemReady` state after Binder publication, User readiness, and
    /// Package inventory initialization have completed inside the original owner entry.
    pub(crate) fn system_ready(&self, register: &dyn Fn() -> Result<(), String>,
        register_users: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        self.inner
            .authority
            .system_ready_with_package_recovery(|| {
                register()?;
                self.recover_package_uid_states()?;
                register_users()
            })
            .map_err(|error| error.to_string())?;
        let manager = self.package_manager_internal()?;
        let service = self.clone();
        manager.set_external_sources_policy(move |package, uid| {
            // AppOpsService's original direct checkOperation entry: retain the current Binder
            // caller, delegate chain, nullable package and signed UID; do not use raw mode.
            let target = AidlTarget { uid, r#packageName: package.map(str::to_owned),
                r#attributionTag: None };
            service.r#checkOperation(66, &target, false).map(|mode| match mode {
                0 => 0, // MODE_ALLOWED -> USER_TRUSTED
                2 => 1, // MODE_ERRORED -> USER_BLOCKED
                _ => 2, // USER_DEFAULT
            })
        }).map_err(|error| error.to_string())?;
        self.inner.system_ready.store(true, Ordering::Release);
        Ok(())
    }

    pub(crate) fn is_system_ready(&self) -> bool {
        self.inner.system_ready.load(Ordering::Acquire)
    }

    /// Process-local package suspension/unsuspension broadcast projection.
    pub(crate) fn packages_suspension_changed(
        &self,
        changed_uids: Option<&[i32]>,
        changed_packages: Option<&[Option<String>]>,
    ) -> Result<usize, String> {
        self.inner
            .authority
            .packages_suspension_changed(changed_uids, changed_packages)
            .map_err(|error| error.to_string())
    }

    /// Process-local AMS UID process-state/capability callback.
    pub(crate) fn update_uid_proc_state(
        &self,
        uid: u32,
        process_state: i32,
        capability: u32,
    ) -> Result<(), String> {
        self.inner
            .authority
            .update_uid_proc_state(uid, process_state, capability)
            .map_err(|error| error.to_string())
    }

    /// Process-local AppWidget visibility callback.
    pub(crate) fn update_app_widget_visibility(
        &self,
        uid: u32,
        visible: bool,
    ) -> Result<(), String> {
        self.inner
            .authority
            .update_app_widget_visibility(uid, visible)
            .map_err(|error| error.to_string())
    }

    /// Completes shutdown after the host stopped the AMS owner queue and atomically took its
    /// pending AppOps callbacks. This method performs no Binder identity capture or thread hop.
    pub(crate) fn flush_pending_writes_for_shutdown(
        &self,
        pending: AppOpsPendingWrites,
    ) -> Result<(), String> {
        self.inner
            .authority
            .flush_pending_writes_for_shutdown(pending)
            .map_err(|error| error.to_string())
    }

    /// Notes StorageStatsService's synchronous API-34 `OP_GET_USAGE_STATS` access.
    ///
    /// StorageStats captures its inbound Binder identity before it can be cleared and supplies it
    /// here explicitly. Do not replace it by a fresh `BinderTransactionContext` capture: that
    /// would turn a caller-originated access into a system_server access after an identity clear.
    /// The one immutable CheckOps policy/delegate snapshot is selected exactly once, just as for
    /// the published AppOps Binder transaction.
    pub(crate) fn note_storage_stats_get_usage_stats(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        calling_package: &str,
    ) -> Result<i32, String> {
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::note_operation(
            &snapshot.entry(
                AppOpsBinderCaller {
                    uid: calling_uid,
                    pid: calling_pid,
                    service_pid: self.inner.service_pid,
                },
                self,
            ),
            AppOpsDelegateNoteRequest {
                code: i32::try_from(OP_GET_USAGE_STATS)
                    .map_err(|_| "usage-stats AppOps code exceeds signed range".to_owned())?,
                target: AppOpsDelegateTarget {
                    uid: i32::try_from(calling_uid)
                        .map_err(|_| "usage-stats UID exceeds signed range".to_owned())?,
                    package_name: Some(calling_package.to_owned()),
                    attribution_tag: None,
                },
                // StorageStats notes the caller while handling the same synchronous Binder
                // transaction. API 34's client-side noted-op collector therefore takes its sync
                // path, never the owner async-noted path.
                should_collect_async_noted_op: false,
                // Preserve AppOpsManager's original nullable null message; collection is sync.
                message: None,
                should_collect_message: true,
            },
        )
        .map(|result| result.r#mode)
        .map_err(|error| format!("StorageStats usage-stats AppOps note failed: {error:?}"))
    }

    fn caller(&self, transaction: &BinderTransactionContext) -> AppOpsBinderCaller {
        AppOpsBinderCaller {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid(),
            service_pid: self.inner.service_pid,
        }
    }

    fn proxy_chain(
        &self,
        caller: AppOpsBinderCaller,
        attribution_source: &AppOpsDelegateAttributionSource,
    ) -> Result<AppOpsBinderProxyRequest, Status> {
        let proxy = runtime_attribution_target(attribution_source)?;
        let proxied = match attribution_source.next.first() {
            Some(proxied_source) => runtime_attribution_target(proxied_source)?,
            None => AppOpsBinderTarget {
                // AttributionSource.getNextUid() returns Process.INVALID_UID when the chain has
                // no next node. Runtime state never consumes this sentinel: resolvePackageName
                // sees the null package and terminates note/start/finish at the same AOSP point.
                uid: u32::MAX,
                package_name: None,
                attribution_tag: None,
            },
        };

        // `AttributionSource(Parcel)` performs these checks while directly handling the Binder
        // transaction, before AppOpsService sees the source.
        if caller.uid != ROOT_UID
            && caller.uid % PER_USER_RANGE != SYSTEM_APP_ID
            && caller.uid != proxy.uid
        {
            return Err(security(format!(
                "Calling uid {} doesn't match source uid {}",
                caller.uid, proxy.uid
            )));
        }
        if attribution_source.pid != INVALID_PID && caller.pid != attribution_source.pid {
            return Err(security(format!(
                "Calling pid {} doesn't match source pid {}",
                caller.pid, attribution_source.pid
            )));
        }
        // Both AppOps call sites skip `AttributionSource.isTrusted` for a same-UID source, and a
        // null token makes `isTrusted` false without entering PermissionManager.
        let trusted = if proxy.uid != caller.uid && attribution_source.token.is_some() {
            let attribution_source = attribution_source.to_aidl();
            self.inner
                .attribution_trust
                .is_registered_attribution_source(&attribution_source)?
        } else {
            false
        };
        Ok(AppOpsBinderProxyRequest {
            proxy,
            proxied,
            attribution_source_trusted: trusted,
        })
    }
}

impl Interface for NativeAppOpsService {}

impl AppOpsCheckOpsTerminal for NativeAppOpsService {
    fn check_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateCheckRequest,
    ) -> Result<i32, Status> {
        self.inner
            .authority
            .check_operation(
                caller,
                op_code(request.code)?,
                &runtime_target(&request.target)?,
                request.raw,
            )
            .map_err(authority_status)
    }

    fn check_audio_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateAudioCheckRequest,
    ) -> Result<i32, Status> {
        self.inner
            .authority
            .check_audio_operation(
                caller,
                op_code(request.code)?,
                request.usage,
                &runtime_target(&request.target)?,
            )
            .map_err(authority_status)
    }

    fn note_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateNoteRequest,
    ) -> Result<AidlResult, Status> {
        self.inner
            .authority
            .note_operation(
                caller,
                op_code(request.code)?,
                &runtime_target(&request.target)?,
                request.should_collect_async_noted_op,
                request.message.as_deref(),
                request.should_collect_message,
            )
            .map_err(authority_status)
            .and_then(aidl_result)
    }

    fn note_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateProxyNoteRequest,
    ) -> Result<AidlResult, Status> {
        let chain = self.proxy_chain(caller, &request.attribution_source)?;
        self.inner
            .authority
            .note_proxy_operation(
                caller,
                op_code(request.code)?,
                &chain,
                request.should_collect_async_noted_op,
                request.message.as_deref(),
                request.should_collect_message,
                request.skip_proxy_operation,
            )
            .map_err(authority_status)
            .and_then(aidl_result)
    }

    fn start_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateStartRequest,
    ) -> Result<AidlResult, Status> {
        let inner = self.inner.clone();
        let token = request.client_token.clone();
        self.inner
            .authority
            .start_operation_with_client_registration(
                caller,
                op_code(request.code)?,
                &runtime_target(&request.target)?,
                request.start_if_mode_default,
                request.should_collect_async_noted_op,
                request.message.as_deref(),
                request.should_collect_message,
                nonnegative_flags(request.attribution_flags, "attributionFlags")?,
                request.attribution_chain_id,
                move || NativeAppOpsServiceInner::register_client(&inner, &token),
            )
            .map_err(authority_status)
            .and_then(aidl_result)
    }

    fn start_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateProxyStartRequest,
    ) -> Result<AidlResult, Status> {
        let chain = self.proxy_chain(caller, &request.attribution_source)?;
        let inner = self.inner.clone();
        let token = request.client_token.clone();
        self.inner
            .authority
            .start_proxy_operation_with_client_registration(
                caller,
                op_code(request.code)?,
                &chain,
                request.start_if_mode_default,
                request.should_collect_async_noted_op,
                request.message.as_deref(),
                request.should_collect_message,
                request.skip_proxy_operation,
                nonnegative_flags(request.proxy_attribution_flags, "proxyAttributionFlags")?,
                nonnegative_flags(request.proxied_attribution_flags, "proxiedAttributionFlags")?,
                request.attribution_chain_id,
                move || NativeAppOpsServiceInner::register_client(&inner, &token),
            )
            .map_err(authority_status)
            .and_then(aidl_result)
    }

    fn finish_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateFinishRequest,
    ) -> Result<(), Status> {
        let client_id = self
            .inner
            .client_id(&request.client_token)
            .map_err(illegal_state)?
            .unwrap_or(UNKNOWN_CLIENT_ID);
        self.inner
            .authority
            .finish_operation(
                caller,
                client_id,
                op_code(request.code)?,
                &runtime_target(&request.target)?,
            )
            .map_err(authority_status)?;
        self.inner
            .release_if_inactive(client_id)
            .map_err(illegal_state)
    }

    fn finish_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateProxyFinishRequest,
    ) -> Result<(), Status> {
        let chain = self.proxy_chain(caller, &request.attribution_source)?;
        let client_id = self
            .inner
            .client_id(&request.client_token)
            .map_err(illegal_state)?
            .unwrap_or(UNKNOWN_CLIENT_ID);
        self.inner
            .authority
            .finish_proxy_operation(
                caller,
                client_id,
                op_code(request.code)?,
                &chain,
                request.skip_proxy_operation,
            )
            .map_err(authority_status)?;
        self.inner
            .release_if_inactive(client_id)
            .map_err(illegal_state)
    }
}

impl INativeAppOps for NativeAppOpsService {
    #[cfg(target_os = "android")]
    fn on_framework_appops_transact(&self, code: binder::binder_impl::TransactionCode,
        data: &binder::binder_impl::BorrowedParcel<'_>,
        reply: &mut binder::binder_impl::BorrowedParcel<'_>) -> Option<Result<(), binder::StatusCode>> {
        framework_dispatch::on_transact(self, code, data, reply)
    }
    fn r#checkOperation(&self, code: i32, target: &AidlTarget, raw: bool) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::check_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateCheckRequest {
                code,
                target: AppOpsDelegateTarget::from(target),
                raw,
            },
        )
    }

    fn r#checkAudioOperation(
        &self,
        code: i32,
        usage: i32,
        target: &AidlTarget,
    ) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::check_audio_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateAudioCheckRequest {
                code,
                usage,
                target: AppOpsDelegateTarget::from(target),
            },
        )
    }

    fn r#noteOperation(
        &self,
        code: i32,
        target: &AidlTarget,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
    ) -> binder::Result<AidlResult> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::note_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateNoteRequest {
                code,
                target: AppOpsDelegateTarget::from(target),
                should_collect_async_noted_op,
                message: message.map(str::to_owned),
                should_collect_message,
            },
        )
    }

    fn r#startOperation(
        &self,
        client_token: &SpIBinder,
        code: i32,
        target: &AidlTarget,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        attribution_flags: i32,
        attribution_chain_id: i32,
    ) -> binder::Result<AidlResult> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::start_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateStartRequest {
                client_token: client_token.clone(),
                code,
                target: AppOpsDelegateTarget::from(target),
                start_if_mode_default,
                should_collect_async_noted_op,
                message: message.map(str::to_owned),
                should_collect_message,
                attribution_flags,
                attribution_chain_id,
            },
        )
    }

    fn r#finishOperation(
        &self,
        client_token: &SpIBinder,
        code: i32,
        target: &AidlTarget,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::finish_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateFinishRequest {
                client_token: client_token.clone(),
                code,
                target: AppOpsDelegateTarget::from(target),
            },
        )
    }

    fn r#noteProxyOperation(
        &self,
        code: i32,
        attribution_source: &AttributionSourceState,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        skip_proxy_operation: bool,
    ) -> binder::Result<AidlResult> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::note_proxy_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateProxyNoteRequest {
                code,
                attribution_source: AppOpsDelegateAttributionSource::from_aidl(attribution_source),
                should_collect_async_noted_op,
                message: message.map(str::to_owned),
                should_collect_message,
                skip_proxy_operation,
            },
        )
    }

    fn r#startProxyOperation(
        &self,
        client_token: &SpIBinder,
        code: i32,
        attribution_source: &AttributionSourceState,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        skip_proxy_operation: bool,
        proxy_attribution_flags: i32,
        proxied_attribution_flags: i32,
        attribution_chain_id: i32,
    ) -> binder::Result<AidlResult> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::start_proxy_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateProxyStartRequest {
                client_token: client_token.clone(),
                code,
                attribution_source: AppOpsDelegateAttributionSource::from_aidl(attribution_source),
                start_if_mode_default,
                should_collect_async_noted_op,
                message: message.map(str::to_owned),
                should_collect_message,
                skip_proxy_operation,
                proxy_attribution_flags,
                proxied_attribution_flags,
                attribution_chain_id,
            },
        )
    }

    fn r#finishProxyOperation(
        &self,
        client_token: &SpIBinder,
        code: i32,
        attribution_source: &AttributionSourceState,
        skip_proxy_operation: bool,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let snapshot = self.inner.check_ops.snapshot();
        AppOpsCheckOpsDelegateNext::finish_proxy_operation(
            &snapshot.entry(self.caller(&transaction), self),
            AppOpsDelegateProxyFinishRequest {
                client_token: client_token.clone(),
                code,
                attribution_source: AppOpsDelegateAttributionSource::from_aidl(attribution_source),
                skip_proxy_operation,
            },
        )
    }

    fn r#checkPackage(&self, uid: i32, package_name: Option<&str>) -> binder::Result<i32> {
        // AppOpsService.java requires the String BEFORE UID conversion or
        // verification; this NPE is not caught and converted to MODE_ERRORED.
        let package_name = package_name.ok_or_else(|| native_framework::native_binder_failure_sdk::callback_failure_to_status(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let transaction = BinderTransactionContext::capture();
        let Ok(uid) = u32::try_from(uid) else {
            // verifyAndGetBypass throws for a negative/non-owning UID and checkPackage converts
            // that SecurityException to MODE_ERRORED.
            return Ok(MODE_ERRORED);
        };
        self.inner
            .authority
            .check_package(self.caller(&transaction), uid, package_name)
            .map_err(authority_status)
    }

    fn r#permissionToOpCode(&self, permission_name: Option<&str>) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        // AppOpsService.java delegates this real Binder operation to its process's Framework.
        // No identity clearing or conversion of failed metadata into OP_NONE occurs here.
        native_framework::native_appops_framework_client::permission_to_op_code(permission_name)
    }

    fn r#shouldCollectNotes(&self, op_code_value: i32) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .should_collect_notes(op_code(op_code_value)?)
            .map_err(authority_status)
    }

    fn r#setUidMode(&self, code: i32, uid: i32, mode: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_uid_mode(self.caller(&transaction), code, uid, mode)
            .map(|_| ())
            .map_err(authority_status)
    }

    fn r#setMode(&self, code: i32, uid: i32, package_name: &str, mode: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_mode(self.caller(&transaction), code, uid, package_name, mode)
            .map_err(authority_status)?;
        self.inner
            .release_all_inactive_clients()
            .map_err(illegal_state)
    }

    fn r#resetAllModes(
        &self,
        requested_user_id: i32,
        requested_package_name: Option<&str>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .reset_all_modes(
                self.caller(&transaction),
                requested_user_id,
                requested_package_name,
            )
            .map_err(authority_status)?;
        self.inner
            .release_all_inactive_clients()
            .map_err(illegal_state)
    }

    fn r#resetPackageOpsNoHistory(&self, package_name: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .reset_package_ops_no_history(self.caller(&transaction), package_name)
            .map_err(authority_status)?;
        self.inner
            .release_all_inactive_clients()
            .map_err(illegal_state)
    }

    fn r#setAudioRestriction(
        &self,
        code: i32,
        usage: i32,
        uid: i32,
        mode: i32,
        exception_packages: Option<&[Option<String>]>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_audio_restriction(
                self.caller(&transaction),
                code,
                usage,
                uid,
                mode,
                exception_packages,
            )
            .map_err(authority_status)
    }

    fn r#setCameraAudioRestriction(&self, mode: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_camera_audio_restriction(self.caller(&transaction), mode)
            .map_err(authority_status)
    }

    fn r#getPackagesForOps(
        &self,
        operations: Option<&[i32]>,
    ) -> binder::Result<Option<Vec<Option<AidlPackageOps>>>> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .get_packages_for_ops(
                self.caller(&transaction),
                runtime_query_operations(operations),
            )
            .map_err(authority_status)?
            .map(aidl_package_ops)
            .transpose()
            .map_err(illegal_state)
    }

    fn r#getOpsForPackage(
        &self,
        uid: i32,
        package_name: &str,
        operations: Option<&[i32]>,
    ) -> binder::Result<Option<Vec<Option<AidlPackageOps>>>> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .get_ops_for_package(
                self.caller(&transaction),
                uid,
                package_name,
                runtime_query_operations(operations),
            )
            .map_err(authority_status)?
            .map(aidl_package_ops)
            .transpose()
            .map_err(illegal_state)
    }

    fn r#getUidOps(
        &self,
        uid: i32,
        operations: Option<&[i32]>,
    ) -> binder::Result<Option<Vec<Option<AidlPackageOps>>>> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .get_uid_ops(
                self.caller(&transaction),
                uid,
                runtime_query_operations(operations),
            )
            .map_err(authority_status)?
            .map(aidl_package_ops)
            .transpose()
            .map_err(illegal_state)
    }

    fn r#isOperationActive(&self, code: i32, uid: i32, package_name: &str) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .is_operation_active(self.caller(&transaction), code, uid, package_name)
            .map_err(authority_status)
    }

    fn r#isProxying(
        &self,
        code: i32,
        proxy_package_name: &str,
        proxy_attribution_tag: &str,
        proxied_uid: i32,
        proxied_package_name: &str,
    ) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        let Ok(code) = u32::try_from(code) else {
            return Ok(false);
        };
        self.inner
            .authority
            .is_proxying(
                self.caller(&transaction),
                code,
                proxy_package_name,
                Some(proxy_attribution_tag),
                android_uid(proxied_uid)?,
                proxied_package_name,
            )
            .map_err(authority_status)
    }

    fn r#startWatchingMode(
        &self,
        op: i32,
        package_name: Option<&str>,
        flags: i32,
        callback: &Strong<dyn INativeAppOpsModeCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        validate_mode_watcher_op(op)?;
        let may_watch_package = self
            .inner
            .authority
            .prepare_watching_mode(caller, package_name)
            .map_err(authority_status)?;
        let callback_binder = callback.as_binder();
        let callback: Arc<dyn AppOpsModeWatcherCallback> = Arc::new(BinderModeWatcherCallback {
            callback: callback.clone(),
        });
        let inner = self.inner.clone();
        let install_inner = inner.clone();
        NativeAppOpsServiceInner::register_watcher(
            &inner,
            WatcherKind::Mode,
            &callback_binder,
            None,
            false,
            move |watcher_id| {
                install_inner
                    .authority
                    .start_watching_mode_after_validation(
                        caller,
                        watcher_id,
                        op,
                        package_name,
                        may_watch_package,
                        flags as u32,
                        callback,
                    )
                    .map(|_| ())
                    .map_err(authority_status)
            },
        )?;
        Ok(())
    }

    fn r#stopWatchingMode(
        &self,
        callback: &Strong<dyn INativeAppOpsModeCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let callback_binder = callback.as_binder();
        self.inner
            .stop_registered_watcher(WatcherKind::Mode, &callback_binder, |watcher_id| {
                self.inner.authority.stop_watching_mode(watcher_id);
            })
    }

    fn r#startWatchingActive(
        &self,
        operations: &[i32],
        callback: &Strong<dyn INativeAppOpsActiveCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        let watched_uid = self
            .inner
            .authority
            .prepare_operation_watcher(caller)
            .map_err(authority_status)?;
        let operations = runtime_operation_codes(operations)?;
        let callback_binder = callback.as_binder();
        let callback: Arc<dyn AppOpsActiveWatcherCallback> =
            Arc::new(BinderActiveWatcherCallback {
                callback: callback.clone(),
            });
        let inner = self.inner.clone();
        let install_inner = inner.clone();
        NativeAppOpsServiceInner::register_watcher(
            &inner,
            WatcherKind::Active,
            &callback_binder,
            None,
            false,
            move |watcher_id| {
                install_inner
                    .authority
                    .start_watching_active_after_permission(
                        caller,
                        watcher_id,
                        operations,
                        watched_uid,
                        callback,
                    )
                    .map(|_| ())
                    .map_err(authority_status)
            },
        )?;
        Ok(())
    }

    fn r#stopWatchingActive(
        &self,
        callback: &Strong<dyn INativeAppOpsActiveCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let callback_binder = callback.as_binder();
        self.inner
            .stop_registered_watcher(WatcherKind::Active, &callback_binder, |watcher_id| {
                self.inner.authority.stop_watching_active(watcher_id);
            })
    }

    fn r#startWatchingStarted(
        &self,
        operations: &[i32],
        callback: &Strong<dyn INativeAppOpsStartedCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        let watched_uid = self
            .inner
            .authority
            .prepare_operation_watcher(caller)
            .map_err(authority_status)?;
        let operations = runtime_operation_codes(operations)?;
        if operations.is_empty() {
            return Err(illegal_argument("Ops cannot be null or empty"));
        }
        let callback_binder = callback.as_binder();
        let callback: Arc<dyn AppOpsStartedWatcherCallback> =
            Arc::new(BinderStartedWatcherCallback {
                callback: callback.clone(),
            });
        let inner = self.inner.clone();
        let install_inner = inner.clone();
        NativeAppOpsServiceInner::register_watcher(
            &inner,
            WatcherKind::Started,
            &callback_binder,
            None,
            false,
            move |watcher_id| {
                install_inner
                    .authority
                    .start_watching_started_after_permission(
                        caller,
                        watcher_id,
                        operations,
                        watched_uid,
                        callback,
                    )
                    .map(|_| ())
                    .map_err(authority_status)
            },
        )?;
        Ok(())
    }

    fn r#stopWatchingStarted(
        &self,
        callback: &Strong<dyn INativeAppOpsStartedCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let callback_binder = callback.as_binder();
        self.inner
            .stop_registered_watcher(WatcherKind::Started, &callback_binder, |watcher_id| {
                self.inner.authority.stop_watching_started(watcher_id);
            })
    }

    fn r#startWatchingNoted(
        &self,
        operations: &[i32],
        callback: &Strong<dyn INativeAppOpsNotedCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        let watched_uid = self
            .inner
            .authority
            .prepare_operation_watcher(caller)
            .map_err(authority_status)?;
        let operations = runtime_operation_codes(operations)?;
        if operations.is_empty() {
            return Err(illegal_argument("Ops cannot be null or empty"));
        }
        let callback_binder = callback.as_binder();
        let callback: Arc<dyn AppOpsNotedWatcherCallback> = Arc::new(BinderNotedWatcherCallback {
            callback: callback.clone(),
        });
        let inner = self.inner.clone();
        let install_inner = inner.clone();
        NativeAppOpsServiceInner::register_watcher(
            &inner,
            WatcherKind::Noted,
            &callback_binder,
            None,
            false,
            move |watcher_id| {
                install_inner
                    .authority
                    .start_watching_noted_after_permission(
                        caller,
                        watcher_id,
                        operations,
                        watched_uid,
                        callback,
                    )
                    .map(|_| ())
                    .map_err(authority_status)
            },
        )?;
        Ok(())
    }

    fn r#stopWatchingNoted(
        &self,
        callback: &Strong<dyn INativeAppOpsNotedCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let callback_binder = callback.as_binder();
        self.inner
            .stop_registered_watcher(WatcherKind::Noted, &callback_binder, |watcher_id| {
                self.inner.authority.stop_watching_noted(watcher_id);
            })
    }

    fn r#startWatchingAsyncNoted(
        &self,
        package_name: &str,
        callback: &Strong<dyn INativeAppOpsAsyncNotedCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        self.inner
            .authority
            .verify_async_noted_package(caller, package_name)
            .map_err(authority_status)?;
        let callback_binder = callback.as_binder();
        let callback: Arc<dyn AppOpsAsyncNotedCallback> = Arc::new(BinderAsyncNotedCallback {
            callback: callback.clone(),
        });
        let inner = self.inner.clone();
        let install_inner = inner.clone();
        NativeAppOpsServiceInner::register_watcher(
            &inner,
            WatcherKind::AsyncNoted,
            &callback_binder,
            Some((caller.uid, package_name.to_owned())),
            true,
            move |callback_id| {
                install_inner
                    .authority
                    .start_watching_async_noted_after_package_verification(
                        caller,
                        package_name,
                        callback_id,
                        callback,
                    );
                Ok(())
            },
        )?;
        Ok(())
    }

    fn r#stopWatchingAsyncNoted(
        &self,
        package_name: &str,
        callback: &Strong<dyn INativeAppOpsAsyncNotedCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        self.inner
            .authority
            .verify_async_noted_package(caller, package_name)
            .map_err(authority_status)?;
        self.inner
            .stop_async_watcher(caller, package_name, &callback.as_binder())
    }

    fn r#extractAsyncOps(
        &self,
        package_name: &str,
    ) -> binder::Result<Option<Vec<Option<AidlAsyncNotedOp>>>> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .extract_async_ops(self.caller(&transaction), package_name)
            .map_err(authority_status)?
            .map(|operations| {
                operations
                    .iter()
                    .map(aidl_async_noted_op)
                    .map(|operation| operation.map(Some))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()
            .map_err(illegal_state)
    }

    fn r#setUserRestrictions(
        &self,
        enabled_restrictions: &[String],
        token: &SpIBinder,
        user_handle: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        let enabled_restrictions = enabled_restrictions
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        let plan = self
            .inner
            .authority
            .prepare_user_restrictions(caller, &enabled_restrictions)
            .map_err(authority_status)?;
        for (code, restricted) in plan {
            let inner = self.inner.clone();
            NativeAppOpsServiceInner::apply_user_restriction(&inner, token, |token_id| {
                inner
                    .authority
                    .set_user_restriction_after_authorization(
                        token_id,
                        code,
                        restricted,
                        user_handle,
                        None,
                    )
                    .map(|_| ())
                    .map_err(authority_status)
            })?;
        }
        Ok(())
    }

    fn r#setUserRestriction(
        &self,
        code: i32,
        restricted: bool,
        token: &SpIBinder,
        user_handle: i32,
        excluded_package_tags: &[AidlPackageTags],
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        let code = self
            .inner
            .authority
            .authorize_user_restriction(caller, code, user_handle)
            .map_err(authority_status)?;
        let exclusions = runtime_package_tags(excluded_package_tags)?;
        let inner = self.inner.clone();
        NativeAppOpsServiceInner::apply_user_restriction(&inner, token, |token_id| {
            inner
                .authority
                .set_user_restriction_after_authorization(
                    token_id,
                    code,
                    restricted,
                    user_handle,
                    exclusions,
                )
                .map(|_| ())
                .map_err(authority_status)
        })
    }

    fn r#removeUser(&self, user_handle: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .remove_user(self.caller(&transaction), user_handle)
    }

    fn r#getHistoricalOps(
        &self,
        request: &AidlHistoricalRequest,
        callback: &Strong<dyn INativeHistoricalOpsCallback>,
    ) -> binder::Result<()> {
        query_historical(self, request, binder_historical_callback(callback))
    }

    fn r#getHistoricalOpsFromDiskRaw(
        &self,
        request: &AidlHistoricalRequest,
        callback: &Strong<dyn INativeHistoricalOpsCallback>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let caller = self.caller(&transaction);
        let mut query = runtime_historical_query(request)?;
        self.inner
            .authority
            .authorize_raw_historical_query(caller)
            .map_err(authority_status)?;
        if query.history_flags & HISTORY_FLAG_GET_ATTRIBUTION_CHAINS != 0 {
            query.attribution_exempt_packages = self
                .inner
                .authority
                .historical_attribution_exempt_packages()
                .map_err(authority_status)?;
        }
        historical_dispatcher(&self.inner)?
            .enqueue_raw_disk(query, binder_historical_callback(callback))
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#setHistoryParameters(
        &self,
        mode: i32,
        base_snapshot_interval_millis: i64,
        interval_compression_multiplier: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .set_history_parameters(
                self.caller(&transaction),
                mode,
                base_snapshot_interval_millis,
                i64::from(interval_compression_multiplier),
            )
            .map_err(authority_status)
    }

    fn r#offsetHistory(&self, offset_millis: i64) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .offset_history(self.caller(&transaction), offset_millis)
            .map_err(authority_status)
    }

    fn r#addHistoricalOps(&self, operations: &AidlHistoricalOps) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .add_historical_ops(
                self.caller(&transaction),
                runtime_historical_ops(operations)?,
            )
            .map_err(authority_status)
    }

    fn r#resetHistoryParameters(&self) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .reset_history_parameters(self.caller(&transaction))
            .map_err(authority_status)
    }

    fn r#clearHistory(&self) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .clear_history(self.caller(&transaction))
            .map_err(authority_status)
    }

    fn r#rebootHistory(&self, offline_duration_millis: i64) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .reboot_history(self.caller(&transaction), offline_duration_millis)
            .map_err(authority_status)
    }

    fn r#reportRuntimeAppOpAccessMessageAndGetConfig(
        &self,
        package_name: &str,
        op_code_value: i32,
        attribution_tag: Option<&str>,
        message: &str,
    ) -> binder::Result<AidlSamplingConfig> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .report_runtime_access_message_and_get_config(
                self.caller(&transaction),
                package_name,
                op_code(op_code_value)?,
                attribution_tag,
                message,
            )
            .map_err(authority_status)
            .and_then(aidl_sampling_config)
    }

    fn r#collectRuntimeAppOpAccessMessage(
        &self,
    ) -> binder::Result<Option<AidlRuntimeAccessMessage>> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .collect_runtime_access_message(self.caller(&transaction))
            .map_err(authority_status)?
            .map(aidl_runtime_access_message)
            .transpose()
            .map_err(illegal_state)
    }

    fn r#reloadNonHistoricalState(&self) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .authority
            .reload_non_historical_state(self.caller(&transaction))
            .map_err(authority_status)
    }
}

fn historical_dispatcher(
    inner: &NativeAppOpsServiceInner,
) -> Result<Arc<AppOpsHistoricalQueryDispatcher>, Status> {
    inner
        .historical_queries
        .clone()
        .ok_or_else(|| illegal_state("AppOps HistoricalRegistry query dispatcher is not bound"))
}

fn binder_historical_callback(
    callback: &Strong<dyn INativeHistoricalOpsCallback>,
) -> Arc<dyn AppOpsHistoricalQueryCallback> {
    Arc::new(BinderHistoricalQueryCallback {
        callback: callback.clone(),
    })
}

// Both the original direct local call and the Native Binder transport enter this same service
// body. Only their RemoteCallback representations differ; authority and Handler stay shared.
fn query_historical(service: &NativeAppOpsService, request: &AidlHistoricalRequest,
    callback: Arc<dyn AppOpsHistoricalQueryCallback>) -> binder::Result<()> {
    let package_manager = service.inner.authority.context_package_manager().map_err(authority_status)?;
    let transaction = BinderTransactionContext::capture();
    let caller = service.caller(&transaction);
    let mut query = runtime_historical_query(request)?;
    match service.inner.authority.authorize_historical_query(caller, query.filter.uid, package_manager)
        .map_err(authority_status)? {
        AppOpsHistoricalAccess::Allowed => {
            if query.history_flags & HISTORY_FLAG_GET_ATTRIBUTION_CHAINS != 0 {
                query.attribution_exempt_packages = service.inner.authority
                    .historical_attribution_exempt_packages().map_err(authority_status)?;
            }
            historical_dispatcher(&service.inner)?.enqueue(query, callback)
                .map_err(|error| illegal_state(error.to_string()))
        }
        AppOpsHistoricalAccess::EmptyCallback => historical_dispatcher(&service.inner)?
            .enqueue_empty(callback).map_err(|error| illegal_state(error.to_string())),
        AppOpsHistoricalAccess::DropCallback => Ok(()),
    }
}

fn runtime_historical_query(
    request: &AidlHistoricalRequest,
) -> Result<AppOpsHistoricalQuery, Status> {
    let uid = match (request.r#filterByUid, request.r#uid) {
        // ensureHistoricalOpRequestIsValid excludes only INVALID_UID, not every negative
        // signed UID. Preserve its bit pattern in the existing native UID filter.
        (true, uid) if uid != -1 => Some(uid as u32),
        (false, -1) => None,
        _ => {
            return Err(illegal_argument(
                "historical UID filter and INVALID_UID sentinel disagree",
            ))
        }
    };
    let package_name = match (
        request.r#filterByPackageName,
        request.r#packageName.as_ref(),
    ) {
        (true, Some(package_name)) => Some(package_name.clone()),
        (true, None) => return Err(Status::new_exception_str(ExceptionCode::NULL_POINTER, None::<&str>)),
        (false, None) => None,
        _ => {
            return Err(illegal_argument(
                "historical package filter and nullable package disagree",
            ))
        }
    };
    if !request.r#filterByAttributionTag && request.r#attributionTag.is_some() {
        return Err(illegal_argument(
            "historical attribution tag requires its filter bit",
        ));
    }
    let op_codes = match (request.r#filterByOpCodes, request.r#opCodes.as_deref()) {
        (true, Some(op_codes)) => {
            let mut result = BTreeSet::new();
            for &code in op_codes {
                let code = op_code(code)?;
                if code >= NUM_OPS {
                    return Err(illegal_argument(format!("Bad operation #{code}")));
                }
                result.insert(code);
            }
            Some(result)
        }
        (true, None) => return Err(Status::new_exception_str(ExceptionCode::NULL_POINTER, None::<&str>)),
        (false, None) => None,
        _ => {
            return Err(illegal_argument(
                "historical operation filter and nullable code array disagree",
            ))
        }
    };
    // Original validation checks fields/filter before time bounds and finally op flags.
    if request.r#beginTimeMillis < 0 || request.r#endTimeMillis <= request.r#beginTimeMillis {
        return Err(illegal_argument(
            "historical beginTimeMillis must be non-negative and less than endTimeMillis",
        ));
    }
    let flags = nonnegative_flags(request.r#flags, "historical op flags")?;
    if flags & !OP_FLAGS_ALL != 0 {
        return Err(illegal_argument("invalid historical AppOps flags"));
    }
    Ok(AppOpsHistoricalQuery {
        begin_time_millis: request.r#beginTimeMillis,
        end_time_millis: request.r#endTimeMillis,
        history_flags: request.r#historyFlags as u32,
        filter: AppOpsHistoricalFilter {
            uid,
            package_name,
            attribution_tag: request.r#attributionTag.clone(),
            filter_by_attribution_tag: request.r#filterByAttributionTag,
            op_codes,
            flags,
        },
        attribution_exempt_packages: BTreeSet::new(),
    })
}

fn runtime_historical_ops(operations: &AidlHistoricalOps) -> Result<AppOpsHistoricalOps, Status> {
    if operations.r#beginTimeMillis > operations.r#endTimeMillis {
        return Err(illegal_argument(
            "historical beginTimeMillis must not exceed endTimeMillis",
        ));
    }
    let mut result =
        AppOpsHistoricalOps::new(operations.r#beginTimeMillis, operations.r#endTimeMillis);
    for entry in &operations.r#aggregateEntries {
        let code = op_code(entry.r#opCode)?;
        if code >= NUM_OPS {
            return Err(illegal_argument(format!("Bad operation #{code}")));
        }
        let uid = android_uid(entry.r#uid)?;
        let flags = nonnegative_flags(entry.r#flags, "historical op flags")?;
        if flags & !OP_FLAGS_ALL != 0 {
            return Err(illegal_argument("invalid historical AppOps flags"));
        }
        if entry.r#accessCount != 0 {
            result.increase_access_count(
                code,
                uid,
                &entry.r#packageName,
                entry.r#attributionTag.as_deref(),
                entry.r#uidState,
                flags,
                entry.r#accessCount,
            );
        }
        if entry.r#rejectCount != 0 {
            result.increase_reject_count(
                code,
                uid,
                &entry.r#packageName,
                entry.r#attributionTag.as_deref(),
                entry.r#uidState,
                flags,
                entry.r#rejectCount,
            );
        }
        if entry.r#accessDurationMillis != 0 {
            result.increase_access_duration(
                code,
                uid,
                &entry.r#packageName,
                entry.r#attributionTag.as_deref(),
                entry.r#uidState,
                flags,
                entry.r#accessDurationMillis,
            );
        }
    }
    Ok(result)
}

fn aidl_sampling_config(config: AppOpsSamplingConfig) -> Result<AidlSamplingConfig, Status> {
    Ok(AidlSamplingConfig {
        r#sampledOpCode: config.sampled_op_code,
        r#acceptableLeftDistance: i32::try_from(config.acceptable_left_distance)
            .map_err(|_| illegal_state("sampling distance exceeds signed Binder range"))?,
        r#expirationTimeMillis: config.expiration_time_millis,
    })
}

fn aidl_runtime_access_message(
    message: AppOpsRuntimeAccessMessage,
) -> Result<AidlRuntimeAccessMessage, String> {
    Ok(AidlRuntimeAccessMessage {
        r#uid: signed_callback_value(message.uid, "runtime-message UID")?,
        r#opCode: signed_callback_value(message.code, "runtime-message operation")?,
        r#packageName: message.package_name,
        r#attributionTag: message.attribution_tag,
        r#message: message.message,
        r#samplingStrategy: message.sampling_strategy,
    })
}

fn aidl_historical_result(
    result: AppOpsHistoricalQueryResult,
) -> Result<AidlHistoricalResult, String> {
    let mut aggregate_entries = Vec::with_capacity(result.aggregate.entries().len());
    for (key, metrics) in result.aggregate.entries() {
        aggregate_entries.push(AidlHistoricalAggregateEntry {
            r#opCode: signed_history_value(key.op_code, "operation")?,
            r#uid: signed_history_value(key.uid, "UID")?,
            r#packageName: key.package_name.clone(),
            r#attributionTag: key.attribution_tag.clone(),
            r#uidState: key.uid_state,
            r#flags: signed_history_value(key.flags, "flags")?,
            r#accessCount: metrics.access_count,
            r#rejectCount: metrics.reject_count,
            r#accessDurationMillis: metrics.access_duration_millis,
        });
    }
    let mut discrete_accesses = Vec::with_capacity(result.discrete_accesses.len());
    for access in result.discrete_accesses {
        let mut states = Vec::with_capacity(access.states.len());
        for (key, state) in access.states {
            let proxy = state
                .proxy
                .map(|proxy| -> Result<AidlHistoricalDiscreteProxy, String> {
                    Ok(AidlHistoricalDiscreteProxy {
                        r#uid: signed_history_value(proxy.uid, "proxy UID")?,
                        r#packageName: proxy.package_name,
                        r#attributionTag: proxy.attribution_tag,
                    })
                })
                .transpose()?;
            states.push(AidlHistoricalDiscreteState {
                r#uidState: key.uid_state,
                r#flags: signed_history_value(key.flags, "discrete flags")?,
                r#durationMillis: state.duration_millis,
                proxy,
            });
        }
        discrete_accesses.push(AidlHistoricalDiscreteAccess {
            r#opCode: signed_history_value(access.op_code, "discrete operation")?,
            r#uid: signed_history_value(access.uid, "discrete UID")?,
            r#packageName: access.package_name,
            r#attributionTag: access.attribution_tag,
            r#accessTimeMillis: access.access_time_millis,
            states,
        });
    }
    Ok(AidlHistoricalResult {
        r#beginTimeMillis: result.aggregate.begin_time_millis(),
        r#endTimeMillis: result.aggregate.end_time_millis(),
        r#aggregateEntries: aggregate_entries,
        r#discreteAccesses: discrete_accesses,
    })
}

fn signed_history_value(value: u32, label: &str) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| format!("historical {label} {value} exceeds signed Binder"))
}

fn runtime_package_tags(entries: &[AidlPackageTags]) -> Result<Option<AppOpsPackageTags>, Status> {
    if entries.is_empty() {
        return Ok(None);
    }
    let mut packages = BTreeMap::new();
    for entry in entries {
        if packages.contains_key(&entry.r#packageName) {
            return Err(illegal_argument(format!(
                "duplicate PackageTagsList package {:?}",
                entry.r#packageName
            )));
        }
        if entry.r#wildcard {
            if entry.r#includeNullAttributionTag || !entry.r#attributionTags.is_empty() {
                return Err(illegal_argument(
                    "wildcard PackageTagsList entry cannot also contain exact tags",
                ));
            }
            packages.insert(entry.r#packageName.clone(), BTreeSet::new());
            continue;
        }
        let mut tags = entry
            .r#attributionTags
            .iter()
            .cloned()
            .map(Some)
            .collect::<BTreeSet<_>>();
        if entry.r#includeNullAttributionTag {
            tags.insert(None);
        }
        if tags.is_empty() {
            return Err(illegal_argument(
                "non-wildcard PackageTagsList entry requires an attribution tag",
            ));
        }
        packages.insert(entry.r#packageName.clone(), tags);
    }
    Ok(Some(AppOpsPackageTags::new(packages)))
}

fn runtime_target(target: &AppOpsDelegateTarget) -> Result<AppOpsBinderTarget, Status> {
    Ok(AppOpsBinderTarget {
        uid: android_uid(target.uid)?,
        package_name: target.package_name.clone(),
        attribution_tag: target.attribution_tag.clone(),
    })
}

fn runtime_query_operations(operations: Option<&[i32]>) -> Option<Vec<u32>> {
    operations.map(|operations| {
        operations
            .iter()
            .filter_map(|&code| u32::try_from(code).ok())
            .filter(|&code| code < NUM_OPS)
            .collect()
    })
}

fn aidl_package_ops(
    snapshots: Vec<AppOpsPackageOpsSnapshot>,
) -> Result<Vec<Option<AidlPackageOps>>, String> {
    snapshots
        .into_iter()
        .map(|snapshot| {
            let operations = snapshot
                .operations
                .into_iter()
                .map(|operation| {
                    let attributions = operation
                        .attributed_operations
                        .into_iter()
                        .map(|attribution| {
                            let access_events = attribution
                                .access_events
                                .into_iter()
                                .map(aidl_op_event)
                                .collect::<Result<Vec<_>, _>>()?;
                            let reject_events = attribution
                                .reject_events
                                .into_iter()
                                .map(aidl_op_event)
                                .collect::<Result<Vec<_>, _>>()?;
                            Ok(AidlAttributedOp {
                                r#attributionTag: attribution.attribution_tag,
                                r#running: attribution.running_clients != 0,
                                r#accessEvents: access_events,
                                r#rejectEvents: reject_events,
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    Ok(AidlOpEntry {
                        r#code: signed_callback_value(operation.code, "query operation")?,
                        r#mode: operation.mode,
                        attributions,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Some(AidlPackageOps {
                r#packageName: snapshot.package_name,
                r#uid: signed_callback_value(snapshot.uid, "query UID")?,
                operations,
            }))
        })
        .collect()
}

fn aidl_op_event(
    (key, event): (
        crate::native_appops_runtime::AppOpsEventKey,
        crate::native_appops_runtime::AppOpsAccessEvent,
    ),
) -> Result<AidlOpEvent, String> {
    let proxy = event
        .proxy
        .map(|proxy| -> Result<AidlProxyInfo, String> {
            Ok(AidlProxyInfo {
                r#uid: signed_callback_value(proxy.uid, "proxy UID")?,
                r#packageName: proxy.package_name,
                r#attributionTag: proxy.attribution_tag,
            })
        })
        .transpose()?;
    Ok(AidlOpEvent {
        r#uidState: key.uid_state,
        r#flags: key.flags as i32,
        r#noteTimeMillis: event.note_time_millis,
        r#durationMillis: event.duration_millis,
        proxy,
    })
}

fn validate_mode_watcher_op(op: i32) -> Result<(), Status> {
    if op < -1 || op >= i32::try_from(NUM_OPS).unwrap_or(i32::MAX) {
        Err(illegal_argument(format!("Invalid op code: {op}")))
    } else {
        Ok(())
    }
}

fn runtime_operation_codes(operations: &[i32]) -> Result<Vec<u32>, Status> {
    operations
        .iter()
        .map(|&code| {
            let code = op_code(code)?;
            if code >= NUM_OPS {
                Err(illegal_argument(format!("Bad operation #{code}")))
            } else {
                Ok(code)
            }
        })
        .collect()
}

fn aidl_async_noted_op(operation: &AppOpsAsyncNotedOp) -> Result<AidlAsyncNotedOp, String> {
    Ok(AidlAsyncNotedOp {
        r#code: signed_callback_value(operation.code, "operation")?,
        r#notingUid: signed_callback_value(operation.noting_uid, "noting UID")?,
        r#attributionTag: operation.attribution_tag.clone(),
        r#message: operation.message.clone(),
        r#timeMillis: operation.time_millis,
    })
}

fn signed_callback_value(value: u32, label: &str) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| format!("AppOps callback {label} {value} exceeds Binder int"))
}

fn runtime_attribution_target(
    source: &AppOpsDelegateAttributionSource,
) -> Result<AppOpsBinderTarget, Status> {
    Ok(AppOpsBinderTarget {
        uid: android_uid(source.uid)?,
        package_name: source.package_name.clone(),
        attribution_tag: source.attribution_tag.clone(),
    })
}

fn aidl_result(result: AppOpsBinderResult) -> Result<AidlResult, Status> {
    Ok(AidlResult {
        r#mode: result.mode,
        r#code: i32::try_from(result.code)
            .map_err(|_| illegal_state("AppOps result code is outside signed Binder range"))?,
        r#attributionTag: result.attribution_tag,
        r#packageName: result.package_name,
    })
}

fn android_uid(uid: i32) -> Result<u32, Status> {
    u32::try_from(uid).map_err(|_| illegal_argument("negative Android UID"))
}

fn op_code(code: i32) -> Result<u32, Status> {
    u32::try_from(code).map_err(|_| illegal_argument(format!("Bad operation #{code}")))
}

fn nonnegative_flags(flags: i32, name: &str) -> Result<u32, Status> {
    u32::try_from(flags).map_err(|_| illegal_argument(format!("negative {name}")))
}

fn authority_status(error: AppOpsBinderError) -> Status {
    match error {
        AppOpsBinderError::Thrown(error) => Arc::try_unwrap(error).unwrap_or_else(|error| unsafe {
            native_framework::native_appops_raw_abi::StatusRef::borrow(&error).copy_result()
                .expect_err("retained original AppOps exception")
        }),
        AppOpsBinderError::Security(message) => security(message),
        AppOpsBinderError::IllegalArgument(message) => illegal_argument(message),
        native @ (AppOpsBinderError::Environment(_) | AppOpsBinderError::Owner(_)) =>
            native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(native)),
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

fn activity_manager_binder_error(error: Status) -> String {
    format!("AppOps ActivityManager adapter call failed: {error:?}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use binder::ThreadState;
    use crate::native_appops_runtime::{
        AppOpsActivityManagerQueue, AppOpsActivityManagerQueueHandle, AppOpsAsyncNotedOps,
        AppOpsAudioRestrictions, AppOpsBinderEnvironment, AppOpsBinderPermission,
        AppOpsModeAuthority, AppOpsModeOwner, AppOpsModeWatcherEnvironment, AppOpsModeWatchers,
        AppOpsOperationOwner, AppOpsOperationWatcherEnvironment, AppOpsOperationWatchers,
        AppOpsPackageFacts, AppOpsRestrictionAuthority, AppOpsRuntimeMessageCollector,
        AppOpsUidStateEnvironment, AppOpsUidStateSettleTimes, AppOpsUidStateTracker,
        SystemAppOpsOperationClock, ATTRIBUTION_CHAIN_ID_NONE,
    };
    use native_handler_runtime::{Handler, Looper, PollResult};
    use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsActiveCallback::{
        BnNativeAppOpsActiveCallback, INativeAppOpsActiveCallback,
    };
    use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsAsyncNotedCallback::{
        BnNativeAppOpsAsyncNotedCallback, INativeAppOpsAsyncNotedCallback,
    };
    use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsModeCallback::{
        BnNativeAppOpsModeCallback, INativeAppOpsModeCallback,
    };
    use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsNotedCallback::{
        BnNativeAppOpsNotedCallback, INativeAppOpsNotedCallback,
    };
    use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsStartedCallback::{
        BnNativeAppOpsStartedCallback, INativeAppOpsStartedCallback,
    };
    use crate::native_appops_state::{
        AppOpCatalog, AppOpsFiles, AppOpsState, MODE_ALLOWED, MODE_DEFAULT, MODE_IGNORED,
    };
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct OwnerEnvironment {
        app_id: u32,
    }

    impl AppOpsBinderEnvironment for OwnerEnvironment {
        fn context_check_permission(&self, _: &str, _: i32, _: i32) -> binder::Result<i32> { Ok(0) }
        fn context_enforce_permission(&self, _: &str, _: i32, _: i32, _: &str) -> binder::Result<()> { Ok(()) }
        fn package_exists(&self, _package_name: &str) -> Result<bool, String> {
            Ok(true)
        }

        fn filter_app_access(
            &self,
            _package_name: &str,
            _calling_uid: u32,
            _user_id: u32,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn package_facts(
            &self,
            _package_name: &str,
            _user_id: u32,
        ) -> Result<Option<AppOpsPackageFacts>, String> {
            Ok(Some(AppOpsPackageFacts {
                app_id: self.app_id,
                attribution_tags: BTreeSet::new(),
                privileged: false,
                record_audio_restriction_exempt: false,
                suspended: false,
            }))
        }

        fn package_attribution_tags(&self, _: &str)
            -> Result<Option<BTreeSet<String>>, String> { Ok(Some(BTreeSet::new())) }

        fn sdk_sandbox_package_name(&self) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn enforce_valid_attribution_tag(
            &self,
            _package_name: &str,
            _user_id: u32,
            _calling_uid: u32,
        ) -> Result<bool, String> {
            Ok(true)
        }

        fn has_permission(
            &self,
            _permission: AppOpsBinderPermission,
            _pid: i32,
            _uid: u32,
        ) -> Result<bool, String> {
            Ok(true)
        }

        fn activity_manager_internal(&self) -> Option<crate::native_appops_runtime::AppOpsInstrumentationQuery> {
            Some(Arc::new(|_| -1))
        }

        fn package_manager(&self) -> binder::Result<Option<Arc<dyn crate::native_appops_runtime::AppOpsPackageManager>>> {
            struct PackageManager(u32);
            impl crate::native_appops_runtime::AppOpsPackageManager for PackageManager {
                fn permission_controller_package_name(&self) -> binder::Result<String> {
                    Ok("permission.controller".to_owned())
                }
                fn package_uid_for_user(&self, _: &str, user: i32) -> binder::Result<Option<i32>> {
                    Ok(Some(user.wrapping_mul(100_000).wrapping_add(self.0 as i32)))
                }
            }
            Ok(Some(Arc::new(PackageManager(self.app_id))))
        }

        fn indicator_exempted_packages(&self) -> Result<BTreeSet<String>, String> {
            Ok(BTreeSet::new())
        }

        fn all_user_ids(&self) -> binder::Result<Vec<i32>> {
            Ok(vec![0, 10])
        }

        fn permission_collects_notes(&self, _permission_name: &str) -> Result<bool, String> {
            Ok(false)
        }
    }

    #[derive(Default)]
    struct RuntimeEnvironment;

    impl AppOpsUidStateEnvironment for RuntimeEnvironment {
        fn is_pending_top_uid(&self, _uid: u32) -> bool {
            false
        }

        fn is_temp_allowlisted_for_fgs_while_in_use(&self, _uid: u32) -> bool {
            false
        }
    }

    impl AppOpsModeWatcherEnvironment for RuntimeEnvironment {
        fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
            Ok(vec![resolved_package(uid).to_owned()])
        }

        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    impl AppOpsOperationWatcherEnvironment for RuntimeEnvironment {
        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    impl AppOpsRuntimeMessageCollector for RuntimeEnvironment {
        fn report_async_runtime_access_message(
            &self,
            _uid: u32,
            _package_name: &str,
            _code: u32,
            _attribution_tag: Option<&str>,
            _message: &str,
        ) {
        }
    }

    #[derive(Default)]
    struct TrustEnvironment {
        calls: AtomicUsize,
        rejected: AtomicBool,
    }

    impl AppOpsAttributionTrustEnvironment for TrustEnvironment {
        fn is_registered_attribution_source(
            &self,
            _attribution_source: &AttributionSourceState,
        ) -> binder::Result<bool> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.rejected.load(Ordering::SeqCst) {
                return Err(security("attribution rejected".to_owned()));
            }
            Ok(true)
        }
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct ModeCallbackCall {
        op: i32,
        uid: i32,
        package_name: Option<String>,
    }

    struct RecordingModeCallback {
        calls: Arc<Mutex<Vec<ModeCallbackCall>>>,
    }

    impl Interface for RecordingModeCallback {}

    impl INativeAppOpsModeCallback for RecordingModeCallback {
        fn r#opChanged(&self, op: i32, uid: i32, package_name: Option<&str>) -> binder::Result<()> {
            self.calls.lock().unwrap().push(ModeCallbackCall {
                op,
                uid,
                package_name: package_name.map(str::to_owned),
            });
            Ok(())
        }
    }

    struct RecordingActiveCallback {
        calls: Arc<Mutex<Vec<(i32, i32, bool)>>>,
    }

    impl Interface for RecordingActiveCallback {}

    impl INativeAppOpsActiveCallback for RecordingActiveCallback {
        fn r#opActiveChanged(
            &self,
            code: i32,
            uid: i32,
            _package_name: &str,
            _attribution_tag: Option<&str>,
            active: bool,
            _attribution_flags: i32,
            _attribution_chain_id: i32,
        ) -> binder::Result<()> {
            self.calls.lock().unwrap().push((code, uid, active));
            Ok(())
        }
    }

    struct NoopStartedCallback;

    impl Interface for NoopStartedCallback {}

    impl INativeAppOpsStartedCallback for NoopStartedCallback {
        fn r#opStarted(
            &self,
            _code: i32,
            _uid: i32,
            _package_name: &str,
            _attribution_tag: Option<&str>,
            _flags: i32,
            _result: i32,
            _started_type: i32,
            _attribution_flags: i32,
            _attribution_chain_id: i32,
        ) -> binder::Result<()> {
            Ok(())
        }
    }

    struct NoopNotedCallback;

    impl Interface for NoopNotedCallback {}

    impl INativeAppOpsNotedCallback for NoopNotedCallback {
        fn r#opNoted(
            &self,
            _code: i32,
            _uid: i32,
            _package_name: &str,
            _attribution_tag: Option<&str>,
            _flags: i32,
            _result: i32,
        ) -> binder::Result<()> {
            Ok(())
        }
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct AsyncNotedCallbackCall {
        code: i32,
        noting_uid: i32,
        attribution_tag: Option<String>,
        message: String,
        time_millis: i64,
    }

    struct RecordingAsyncNotedCallback {
        calls: Arc<Mutex<Vec<AsyncNotedCallbackCall>>>,
    }

    impl Interface for RecordingAsyncNotedCallback {}

    impl INativeAppOpsAsyncNotedCallback for RecordingAsyncNotedCallback {
        fn r#opNoted(&self, operation: &AidlAsyncNotedOp) -> binder::Result<()> {
            self.calls.lock().unwrap().push(AsyncNotedCallbackCall {
                code: operation.r#code,
                noting_uid: operation.r#notingUid,
                attribution_tag: operation.r#attributionTag.clone(),
                message: operation.r#message.clone(),
                time_millis: operation.r#timeMillis,
            });
            Ok(())
        }
    }

    struct TestActivityManagerQueue {
        queue: AppOpsActivityManagerQueue,
        looper: Looper,
    }

    impl TestActivityManagerQueue {
        fn attach_current_thread() -> Result<Self, String> {
            let looper = Looper::prepare_current_thread()
                .map_err(|error| format!("test ActivityManager Looper attach failed: {error}"))?;
            let queue = AppOpsActivityManagerQueue::attach_handler(
                Handler::new(&looper),
                Arc::new(|| Ok(())),
            );
            Ok(Self { queue, looper })
        }

        fn handle(&self) -> AppOpsActivityManagerQueueHandle {
            self.queue.handle()
        }

        fn dispatch_ready(&self) -> Result<(), String> {
            loop {
                match self.looper.poll_once(0).map_err(|error| {
                    format!("test ActivityManager Looper dispatch failed: {error}")
                })? {
                    PollResult::Dispatched => {}
                    PollResult::Quit | PollResult::Woken => return Ok(()),
                }
            }
        }

        fn quit(&self, safely: bool) {
            self.queue.quit(safely);
        }
    }

    struct Fixture {
        service: NativeAppOpsService,
        modes: AppOpsModeOwner,
        mode_watchers: Arc<AppOpsModeWatchers>,
        operations: Arc<AppOpsOperationOwner>,
        restrictions: Arc<AppOpsRestrictionAuthority>,
        operation_watchers: Arc<AppOpsOperationWatchers>,
        async_noted: Arc<AppOpsAsyncNotedOps>,
        queue: TestActivityManagerQueue,
        trust: Arc<TrustEnvironment>,
    }

    fn fixture(uid: u32) -> Fixture {
        let catalog = AppOpCatalog::api34(MODE_DEFAULT).unwrap();
        let queue = TestActivityManagerQueue::attach_current_thread().unwrap();
        let runtime = Arc::new(RuntimeEnvironment);
        let mode_watchers =
            AppOpsModeWatchers::attach(queue.handle(), catalog.clone(), runtime.clone()).unwrap();
        let operation_watchers =
            AppOpsOperationWatchers::attach(queue.handle(), catalog.clone(), runtime.clone())
                .unwrap();
        let uid_state = AppOpsUidStateTracker::attach(
            queue.handle(),
            runtime.clone(),
            AppOpsUidStateSettleTimes::default(),
        )
        .unwrap();
        let restrictions = Arc::new(AppOpsRestrictionAuthority::new_with_mode_watchers(
            catalog.clone(),
            mode_watchers.clone(),
        ));
        let modes = AppOpsModeOwner::new_with_mode_watchers(
            AppOpsModeAuthority::new(
                AppOpsState::default(),
                AppOpsFiles::new("/data/local/tmp/native-appops-service-test.xml"),
                catalog,
            ),
            queue.handle(),
            mode_watchers.clone(),
        );
        let async_noted = Arc::new(AppOpsAsyncNotedOps::new(runtime));
        let operations = AppOpsOperationOwner::attach(
            queue.handle(),
            modes.clone(),
            restrictions.clone(),
            uid_state.clone(),
            operation_watchers.clone(),
            async_noted.clone(),
            Arc::new(SystemAppOpsOperationClock::new()),
        )
        .unwrap();
        let authority = AppOpsBinderAuthority::new(
            modes.clone(),
            operations.clone(),
            restrictions.clone(),
            uid_state,
            Arc::new(AppOpsAudioRestrictions::new(mode_watchers.clone())),
            Arc::new(OwnerEnvironment {
                app_id: uid % PER_USER_RANGE,
            }),
        );
        let trust = Arc::new(TrustEnvironment::default());
        Fixture {
            service: NativeAppOpsService::new(authority, trust.clone()).unwrap(),
            modes,
            mode_watchers,
            operations,
            restrictions,
            operation_watchers,
            async_noted,
            queue,
            trust,
        }
    }

    fn resolved_package(uid: u32) -> &'static str {
        match uid % PER_USER_RANGE {
            ROOT_UID => "root",
            2_000 => "com.android.shell",
            1_013 => "media",
            1_041 => "audioserver",
            1_047 => "cameraserver",
            _ => "com.test.native.appops",
        }
    }

    fn attribution_source(
        proxy: &AidlTarget,
        proxied: &AidlTarget,
        proxy_pid: i32,
        token: Option<SpIBinder>,
    ) -> AttributionSourceState {
        AttributionSourceState {
            r#pid: proxy_pid,
            r#uid: proxy.r#uid,
            r#packageName: proxy.r#packageName.clone(),
            r#attributionTag: proxy.r#attributionTag.clone(),
            token,
            r#renouncedPermissions: None,
            r#next: vec![AttributionSourceState {
                r#pid: INVALID_PID,
                r#uid: proxied.r#uid,
                r#packageName: proxied.r#packageName.clone(),
                r#attributionTag: proxied.r#attributionTag.clone(),
                r#token: None,
                r#renouncedPermissions: None,
                r#next: Vec::new(),
            }],
        }
    }

    #[test]
    fn binder_transport_preserves_nested_token_identity_and_unlinks_after_last_finish() {
        let uid = ThreadState::get_calling_uid();
        let fixture = fixture(uid);
        let operations = fixture.operations.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let client_token = service.as_binder();
        let target = AidlTarget {
            r#uid: i32::try_from(uid).unwrap(),
            r#packageName: Some("com.test.native.appops".to_owned()),
            r#attributionTag: None,
        };

        for _ in 0..2 {
            assert_eq!(
                service
                    .r#startOperation(
                        &client_token,
                        26,
                        &target,
                        false,
                        false,
                        Some("camera"),
                        false,
                        0,
                        ATTRIBUTION_CHAIN_ID_NONE,
                    )
                    .unwrap()
                    .r#mode,
                MODE_ALLOWED
            );
        }
        let package_name = resolved_package(uid);
        assert_eq!(
            operations
                .snapshot(uid, package_name, 26, None)
                .unwrap()
                .unfinished_starts,
            2
        );
        service
            .r#finishOperation(&client_token, 26, &target)
            .unwrap();
        assert_eq!(
            operations
                .snapshot(uid, package_name, 26, None)
                .unwrap()
                .unfinished_starts,
            1
        );
        service
            .r#finishOperation(&client_token, 26, &target)
            .unwrap();
        assert_eq!(
            operations
                .snapshot(uid, package_name, 26, None)
                .unwrap()
                .running_clients,
            0
        );
        queue.quit(false);
    }

    #[test]
    fn attribution_source_uid_pid_validation_precedes_same_uid_trust_shortcut() {
        let uid = ThreadState::get_calling_uid();
        let pid = ThreadState::get_calling_pid();
        let fixture = fixture(uid);
        let trust = fixture.trust.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let token = service.as_binder();
        let target = AidlTarget {
            r#uid: i32::try_from(uid).unwrap(),
            r#packageName: Some("com.test.native.appops".to_owned()),
            r#attributionTag: None,
        };
        let proxy = AidlTarget {
            r#uid: target.r#uid,
            r#packageName: target.r#packageName.clone(),
            r#attributionTag: None,
        };
        let mut chain = attribution_source(&proxy, &target, pid.saturating_add(1), Some(token));

        assert_eq!(
            service
                .r#noteProxyOperation(26, &chain, false, Some("camera"), false, false)
                .unwrap_err()
                .exception_code(),
            ExceptionCode::SECURITY
        );
        assert_eq!(trust.calls.load(Ordering::SeqCst), 0);

        chain.r#pid = pid;
        assert_eq!(
            service
                .r#noteProxyOperation(26, &chain, false, Some("camera"), false, false)
                .unwrap()
                .r#mode,
            MODE_ALLOWED
        );
        assert_eq!(trust.calls.load(Ordering::SeqCst), 0);
        queue.quit(false);
    }

    #[test]
    fn cross_uid_trust_receives_the_complete_recursive_attribution_source() {
        let fixture = fixture(10_043);
        let trust = fixture.trust.clone();
        let queue = fixture.queue;
        let token_service = NativeAppOpsService {
            inner: fixture.service.inner.clone(),
        }
        .typed_binder();
        let token = token_service.as_binder();
        let proxy = AidlTarget {
            r#uid: 10_043,
            r#packageName: Some("com.test.native.appops".to_owned()),
            r#attributionTag: Some("proxy".to_owned()),
        };
        let proxied = AidlTarget {
            r#uid: 10_044,
            r#packageName: Some("com.test.proxied".to_owned()),
            r#attributionTag: Some("proxied".to_owned()),
        };
        let mut source = attribution_source(&proxy, &proxied, 1234, Some(token));
        source.r#renouncedPermissions = Some(vec![Some("android.permission.CAMERA".to_owned())]);
        source.r#next[0].r#next.push(AttributionSourceState {
            r#pid: INVALID_PID,
            r#uid: 10_045,
            r#packageName: Some("com.test.tail".to_owned()),
            r#attributionTag: None,
            r#token: None,
            r#renouncedPermissions: None,
            r#next: Vec::new(),
        });
        let chain = fixture
            .service
            .proxy_chain(
                AppOpsBinderCaller {
                    uid: ROOT_UID,
                    pid: 1234,
                    service_pid: 4321,
                },
                &AppOpsDelegateAttributionSource::from_aidl(&source),
            )
            .unwrap();
        assert_eq!(chain.proxy.uid, 10_043);
        assert_eq!(chain.proxied.uid, 10_044);
        assert!(chain.attribution_source_trusted);
        assert_eq!(trust.calls.load(Ordering::SeqCst), 1);
        trust.rejected.store(true, Ordering::SeqCst);
        let caller = AppOpsBinderCaller { uid: ROOT_UID, pid: 1234, service_pid: 4321 };
        let error = fixture.service.proxy_chain(caller,
            &AppOpsDelegateAttributionSource::from_aidl(&source)).err().unwrap();
        assert_eq!(error.exception_code(), binder::ExceptionCode::SECURITY);
        source.r#token = None;
        let untrusted = fixture.service.proxy_chain(caller,
            &AppOpsDelegateAttributionSource::from_aidl(&source)).unwrap();
        assert!(!untrusted.attribution_source_trusted);
        assert_eq!(trust.calls.load(Ordering::SeqCst), 2);
        queue.quit(false);
    }

    #[test]
    fn mode_callback_is_posted_on_activity_manager_handler_and_survives_stop() {
        let uid = ThreadState::get_calling_uid();
        let fixture = fixture(uid);
        let modes = fixture.modes.clone();
        let mode_watchers = fixture.mode_watchers.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let callback = BnNativeAppOpsModeCallback::new_binder(
            RecordingModeCallback {
                calls: calls.clone(),
            },
            BinderFeatures::default(),
        );

        service.r#startWatchingMode(26, None, 0, &callback).unwrap();
        assert_eq!(mode_watchers.watcher_count(), 1);
        assert!(modes.set_uid_mode(uid, 26, MODE_IGNORED).unwrap());
        assert!(calls.lock().unwrap().is_empty());

        // AOSP Handler messages retain the selected callback even if stop occurs before dispatch.
        service.r#stopWatchingMode(&callback).unwrap();
        assert_eq!(mode_watchers.watcher_count(), 0);
        queue.dispatch_ready().unwrap();
        assert_eq!(
            *calls.lock().unwrap(),
            vec![ModeCallbackCall {
                op: 26,
                uid: i32::try_from(uid).unwrap(),
                package_name: Some(resolved_package(uid).to_owned()),
            }]
        );
        queue.quit(false);
    }

    #[test]
    fn operation_watcher_validation_and_handler_lifetime_match_api34() {
        // Same RemoteException-only catch as the parceled RemoteCallback sendResult branch.
        assert!(finish_operation_callback(Err(Status::from(binder::StatusCode::DEAD_OBJECT))).is_ok());
        assert!(finish_operation_callback(Err(Status::new_exception(
            binder::ExceptionCode::SECURITY, None))).is_err());
        let original = crate::native_appops_runtime::historical_consumer_null_pointer();
        let before = native_binder_death::proxy::uncaught_exception(&original).unwrap();
        let callback = finish_operation_callback(Err(original)).unwrap_err();
        let after = callback.uncaught().expect("Handler retains producer Throwable operations");
        assert_eq!(before.readout.context, after.readout.context);
        assert!(after.readout.operations.runtime_exception);
        unsafe {
            before.error.destroy.unwrap()(before.error.payload);
            after.error.destroy.unwrap()(after.error.payload);
        }
        let uid = ThreadState::get_calling_uid();
        let fixture = fixture(uid);
        let operation_watchers = fixture.operation_watchers.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let active_calls = Arc::new(Mutex::new(Vec::new()));
        let active = BnNativeAppOpsActiveCallback::new_binder(
            RecordingActiveCallback {
                calls: active_calls.clone(),
            },
            BinderFeatures::default(),
        );
        let started = BnNativeAppOpsStartedCallback::new_binder(
            NoopStartedCallback,
            BinderFeatures::default(),
        );
        let noted =
            BnNativeAppOpsNotedCallback::new_binder(NoopNotedCallback, BinderFeatures::default());

        // Android 14 accepts an empty active array but rejects empty started/noted arrays.
        service.r#startWatchingActive(&[], &active).unwrap();
        assert_eq!(operation_watchers.active_watcher_count(), 1);
        service.r#stopWatchingActive(&active).unwrap();
        assert_eq!(operation_watchers.active_watcher_count(), 0);
        assert_eq!(
            service
                .r#startWatchingStarted(&[], &started)
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );
        assert_eq!(
            service
                .r#startWatchingNoted(&[], &noted)
                .unwrap_err()
                .exception_code(),
            ExceptionCode::ILLEGAL_ARGUMENT
        );

        service.r#startWatchingActive(&[26], &active).unwrap();
        assert_eq!(
            operation_watchers
                .notify_active_changed(
                    26,
                    uid,
                    resolved_package(uid),
                    None,
                    true,
                    0,
                    ATTRIBUTION_CHAIN_ID_NONE,
                )
                .unwrap(),
            1
        );
        assert!(active_calls.lock().unwrap().is_empty());
        service.r#stopWatchingActive(&active).unwrap();
        queue.dispatch_ready().unwrap();
        assert_eq!(
            *active_calls.lock().unwrap(),
            vec![(26, i32::try_from(uid).unwrap(), true)]
        );
        queue.quit(false);
    }

    #[test]
    fn async_noted_callback_is_inline_and_missed_ops_extract_atomically() {
        let uid = ThreadState::get_calling_uid();
        let fixture = fixture(uid);
        let async_noted = fixture.async_noted.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let callback = BnNativeAppOpsAsyncNotedCallback::new_binder(
            RecordingAsyncNotedCallback {
                calls: calls.clone(),
            },
            BinderFeatures::default(),
        );
        let package_name = resolved_package(uid);
        let target = AidlTarget {
            r#uid: i32::try_from(uid).unwrap(),
            r#packageName: Some(package_name.to_owned()),
            r#attributionTag: Some("camera".to_owned()),
        };

        service
            .r#startWatchingAsyncNoted(package_name, &callback)
            .unwrap();
        assert_eq!(async_noted.watcher_count(), 1);
        service
            .r#noteOperation(26, &target, true, "forwarded", false)
            .unwrap();
        let forwarded = calls.lock().unwrap().clone();
        assert_eq!(forwarded.len(), 1);
        assert_eq!(forwarded[0].code, 26);
        assert_eq!(forwarded[0].noting_uid, i32::try_from(uid).unwrap());
        assert_eq!(forwarded[0].attribution_tag.as_deref(), Some("camera"));
        assert_eq!(forwarded[0].message, "forwarded");

        service
            .r#stopWatchingAsyncNoted(package_name, &callback)
            .unwrap();
        assert_eq!(async_noted.watcher_count(), 0);
        service
            .r#noteOperation(26, &target, true, "missed", false)
            .unwrap();
        assert_eq!(calls.lock().unwrap().len(), 1);
        let missed = service.r#extractAsyncOps(package_name).unwrap().unwrap();
        assert_eq!(missed.len(), 1);
        let missed = missed[0].as_ref().unwrap();
        assert_eq!(missed.r#code, 26);
        assert_eq!(missed.r#message, "missed");
        assert!(service.r#extractAsyncOps(package_name).unwrap().is_none());
        queue.quit(false);
    }

    #[test]
    fn query_active_and_proxying_surfaces_include_running_proxy_events() {
        let uid = ThreadState::get_calling_uid();
        let pid = ThreadState::get_calling_pid();
        let fixture = fixture(uid);
        let modes = fixture.modes.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let client_token = service.as_binder();
        let proxied_uid = uid.checked_add(PER_USER_RANGE).unwrap();
        let proxy = AidlTarget {
            r#uid: i32::try_from(uid).unwrap(),
            r#packageName: Some(resolved_package(uid).to_owned()),
            r#attributionTag: Some("proxy".to_owned()),
        };
        let proxied = AidlTarget {
            r#uid: i32::try_from(proxied_uid).unwrap(),
            r#packageName: Some("com.test.proxied".to_owned()),
            r#attributionTag: Some("proxied".to_owned()),
        };
        let source = attribution_source(&proxy, &proxied, pid, None);

        assert_eq!(
            service
                .r#startProxyOperation(
                    &client_token,
                    26,
                    &source,
                    false,
                    false,
                    Some("proxy camera"),
                    false,
                    false,
                    0,
                    0,
                    ATTRIBUTION_CHAIN_ID_NONE,
                )
                .unwrap()
                .r#mode,
            MODE_ALLOWED
        );
        assert!(service
            .r#isOperationActive(26, proxied.r#uid, "com.test.proxied")
            .unwrap());
        assert!(service
            .r#isProxying(
                26,
                resolved_package(uid),
                "proxy",
                proxied.r#uid,
                "com.test.proxied",
            )
            .unwrap());

        let package_ops = service
            .r#getOpsForPackage(proxied.r#uid, "com.test.proxied", Some(&[26, -1, i32::MAX]))
            .unwrap()
            .unwrap();
        assert_eq!(package_ops.len(), 1);
        let package_ops = package_ops[0].as_ref().unwrap();
        assert_eq!(package_ops.r#uid, proxied.r#uid);
        assert_eq!(package_ops.r#operations.len(), 1);
        let operation = &package_ops.r#operations[0];
        assert_eq!(operation.r#code, 26);
        let attribution = operation
            .r#attributions
            .iter()
            .find(|attribution| attribution.r#running)
            .unwrap();
        let proxy_event = attribution
            .r#accessEvents
            .iter()
            .find(|event| event.r#proxy.is_some())
            .unwrap();
        let proxy_info = proxy_event.r#proxy.as_ref().unwrap();
        assert_eq!(proxy_info.r#uid, i32::try_from(uid).unwrap());
        assert_eq!(
            proxy_info.r#packageName.as_deref(),
            Some(resolved_package(uid))
        );
        assert_eq!(proxy_info.r#attributionTag.as_deref(), Some("proxy"));
        assert!(service.r#getPackagesForOps(Some(&[-1])).unwrap().is_none());

        assert!(modes.set_uid_mode(uid, 27, MODE_IGNORED).unwrap());
        let uid_ops = service
            .r#getUidOps(i32::try_from(uid).unwrap(), Some(&[27, -1]))
            .unwrap()
            .unwrap();
        assert_eq!(uid_ops.len(), 1);
        assert_eq!(uid_ops[0].as_ref().unwrap().r#packageName, None);
        assert_eq!(uid_ops[0].as_ref().unwrap().r#operations[0].r#code, 27);

        service
            .r#finishProxyOperation(&client_token, 26, &source, false)
            .unwrap();
        assert!(!service
            .r#isOperationActive(26, proxied.r#uid, "com.test.proxied")
            .unwrap());
        queue.quit(false);
    }

    #[test]
    fn user_restriction_token_uses_typed_exclusions_and_ams_handler_order() {
        let uid = ThreadState::get_calling_uid();
        let user_id = uid / PER_USER_RANGE;
        let fixture = fixture(uid);
        let restrictions = fixture.restrictions.clone();
        let inner = fixture.service.inner.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let callback = BnNativeAppOpsModeCallback::new_binder(
            RecordingModeCallback {
                calls: calls.clone(),
            },
            BinderFeatures::default(),
        );
        let token = callback.as_binder();

        service.r#startWatchingMode(26, None, 0, &callback).unwrap();
        service
            .r#setUserRestriction(
                26,
                true,
                &token,
                i32::try_from(user_id).unwrap(),
                &[AidlPackageTags {
                    r#packageName: "excluded.pkg".to_owned(),
                    r#wildcard: false,
                    r#includeNullAttributionTag: false,
                    r#attributionTags: vec!["camera".to_owned()],
                }],
            )
            .unwrap();

        assert_eq!(
            restrictions
                .restriction_count(user_id, 26, "ordinary.pkg", Some("camera"))
                .unwrap(),
            1
        );
        assert_eq!(
            restrictions
                .restriction_count(user_id, 26, "excluded.pkg", Some("camera"))
                .unwrap(),
            0
        );
        assert!(calls.lock().unwrap().is_empty());
        queue.dispatch_ready().unwrap();
        assert_eq!(calls.lock().unwrap().len(), 1);

        service
            .r#setUserRestriction(26, false, &token, i32::try_from(user_id).unwrap(), &[])
            .unwrap();
        assert_eq!(
            restrictions
                .restriction_count(user_id, 26, "ordinary.pkg", None)
                .unwrap(),
            0
        );
        assert!(inner
            .restriction_tokens
            .lock()
            .unwrap()
            .registrations
            .is_empty());
        queue.dispatch_ready().unwrap();
        assert_eq!(calls.lock().unwrap().len(), 2);
        queue.quit(false);
    }

    #[test]
    fn global_restriction_adapter_reuses_token_and_cleans_default_and_death() {
        let uid = ThreadState::get_calling_uid();
        let fixture = fixture(uid);
        let inner = fixture.service.inner.clone();
        let restrictions = fixture.restrictions.clone();
        let queue = fixture.queue;
        let token = RawBinder::new(()).as_binder();

        NativeAppOpsServiceInner::apply_global_restriction(&inner, &token, 26, true).unwrap();
        NativeAppOpsServiceInner::apply_global_restriction(&inner, &token, 27, true).unwrap();
        assert_eq!(
            inner
                .global_restriction_tokens
                .lock()
                .unwrap()
                .registrations
                .len(),
            1
        );
        assert_eq!(
            restrictions.restriction_count(0, 26, "pkg", None).unwrap(),
            1
        );
        assert_eq!(
            restrictions.restriction_count(0, 27, "pkg", None).unwrap(),
            1
        );

        NativeAppOpsServiceInner::apply_global_restriction(&inner, &token, 26, false).unwrap();
        assert_eq!(
            inner
                .global_restriction_tokens
                .lock()
                .unwrap()
                .registrations
                .len(),
            1
        );
        let token_id = inner
            .global_restriction_tokens
            .lock()
            .unwrap()
            .registrations[0]
            .id;
        inner.global_restriction_token_died(token_id).unwrap();
        assert!(inner
            .global_restriction_tokens
            .lock()
            .unwrap()
            .registrations
            .is_empty());
        assert_eq!(
            restrictions.restriction_count(0, 27, "pkg", None).unwrap(),
            0
        );

        NativeAppOpsServiceInner::apply_global_restriction(&inner, &token, 26, true).unwrap();
        NativeAppOpsServiceInner::apply_global_restriction(&inner, &token, 26, false).unwrap();
        assert!(inner
            .global_restriction_tokens
            .lock()
            .unwrap()
            .registrations
            .is_empty());

        // Internal setGlobalRestriction stores SparseBooleanArray keys without validating
        // against the public op catalog. Keep this distinct from public Binder validation.
        let unknown_code_token = RawBinder::new(()).as_binder();
        NativeAppOpsServiceInner::apply_global_restriction(
            &inner,
            &unknown_code_token,
            10_000,
            true,
        )
        .unwrap();
        assert_eq!(inner.global_restriction_tokens.lock().unwrap().registrations.len(), 1);
        NativeAppOpsServiceInner::apply_global_restriction(
            &inner, &unknown_code_token, 10_000, false).unwrap();
        assert!(inner
            .global_restriction_tokens
            .lock()
            .unwrap()
            .registrations
            .is_empty());
        queue.quit(false);
    }

    #[test]
    fn user_all_expansion_death_and_remove_user_match_token_lifecycle() {
        let uid = ThreadState::get_calling_uid();
        let fixture = fixture(uid);
        let restrictions = fixture.restrictions.clone();
        let modes = fixture.modes.clone();
        let inner = fixture.service.inner.clone();
        let queue = fixture.queue;
        let service = fixture.service.typed_binder();
        let token_holder = BnNativeAppOpsModeCallback::new_binder(
            RecordingModeCallback {
                calls: Arc::new(Mutex::new(Vec::new())),
            },
            BinderFeatures::default(),
        );
        let token = token_holder.as_binder();
        let system = AppOpsBinderCaller {
            uid: SYSTEM_APP_ID,
            pid: inner.service_pid,
            service_pid: inner.service_pid,
        };

        let plan = inner
            .authority
            .prepare_user_restrictions(
                system,
                &BTreeSet::from(["no_camera".to_owned(), "unknown_key".to_owned()]),
            )
            .unwrap();
        assert_eq!(plan.iter().filter(|(_, restricted)| *restricted).count(), 1);
        assert_eq!(plan.iter().find(|(code, _)| *code == 26), Some(&(26, true)));
        inner
            .authority
            .set_user_restriction_after_authorization(77, 26, true, -1, None)
            .unwrap();
        for user_id in [0, 10] {
            assert_eq!(
                restrictions
                    .restriction_count(user_id, 26, "ordinary.pkg", None)
                    .unwrap(),
                1
            );
        }
        assert!(inner.authority.user_restriction_token_died(77));

        let current_user = uid / PER_USER_RANGE;
        service
            .r#setUserRestriction(26, true, &token, i32::try_from(current_user).unwrap(), &[])
            .unwrap();
        let token_id = inner.restriction_tokens.lock().unwrap().registrations[0].id;
        let state_uid = current_user * PER_USER_RANGE + 10_043;
        assert!(modes.set_uid_mode(state_uid, 26, MODE_IGNORED).unwrap());
        inner
            .remove_user(system, i32::try_from(current_user).unwrap())
            .unwrap();
        assert!(!inner.authority.has_user_restrictions(token_id));
        assert!(inner.restriction_tokens.lock().unwrap().registrations[0].active);
        assert!(!modes.snapshot().uid_modes().contains_key(&state_uid));
        queue.dispatch_ready().unwrap();
        queue.quit(false);
    }

}
