// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemServer NetworkPolicyManagerService constructor and Binder publication.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{
    NativeNetworkPolicyDeviceIdleConfiguration, NativeNetworkPolicyDeviceIdleDependencies,
    NativeNetworkPolicyDeviceIdleOwner, NetworkPolicyFirewall,
};
use crate::native_network_policy_device_idle::policy_logger::PolicyLogger;
use crate::native_network_policy_device_idle::policy_restore::{PolicyReader, Record};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, FromIBinder, Interface, SpIBinder, Status, StatusCode, Strong};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeRegisteredReceiver, ReceiverCallbackError,
    ReceiverRegistrationSpec};
use native_framework::native_activity_manager_framework_client::{RawUidObserver, RawUidObserverCallbacks};
#[cfg(not(native_services_image))]
use crate::native_appstandby_internal_client::{
    AppIdleStateChangeCallback as AppIdleListener, AppIdleStateChangeListener, AppStandbyInternal,
};
#[cfg(native_services_image)]
use crate::native_appstandby_networkpolicy::{
    AppIdleStateChangeListener as AppIdleListener, NativeAppStandbyNetworkPolicyOwner,
};
use native_framework::native_atomic_file::AtomicFile;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_context_abi::StatusRef;
use native_framework::native_context_impl::{
    NativeApplicationContext, NativeContextAppOpsManager, NativeContextCarrierConfigManager,
    NativeContextConnectivityManager, NativeContextNetworkStatsManager,
    NativeContextPowerWhitelistManager, NativeContextUserManager,
};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverRegistration,
    NativeContentObserverTransport};
use super::NativeNetworkPolicySettingsClient;
use native_connectivity_manager_client::{NetworkCallback, NetworkCallbackHandle};
#[cfg(native_services_image)]
use native_framework::native_count_down_latch::CountDownLatch;
#[cfg(not(native_services_image))]
use native_count_down_latch_client::CountDownLatch;
use native_file_path_client::FilePath;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_handler_runtime::{
    CallbackFailure, MessageOptions, TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_FOREGROUND,
};
use native_framework::native_intent::IntentFilter;
use crate::native_multipath_policy_tracker::MultipathPolicyTracker;
use native_framework::native_network_policy_manager_client::{NetworkPolicyServiceLocal, SERVICE_DESCRIPTOR};
use native_framework::native_network_management_client::{
    BaseNetworkObserver, BaseNetworkObserverLocal, NetworkManagementPolicy, ObserverComplete,
};
use native_network_client::Network;
use native_network_request_client::{NetworkCapabilities, NetworkRequestBuilder};
use native_network_stats_manager_client::{UsageCallback, UsageExecutor, UsageTask};
use native_network_template_client::NetworkTemplate;
use native_framework::native_package_client::NativePackageClient;
use native_package_manager_internal_client::PackageManagerInternal;
use crate::native_network_policy_manager_internal::{self, NetworkPolicyManagerInternalTable,
    PolicyPackageName};
use power_manager_internal::{LowPowerModeListener, LowPowerState,
    PowerManagerInternal};
use native_framework::native_process_priority::{get_thread_priority, my_tid, set_current_thread_priority};
use crate::native_service_thread::ServiceThread;
use native_framework::native_subscription_manager_client::OnSubscriptionsChangedListener;
use native_framework::native_system_clock_client::BestClock;
use native_thread_client::{Failure, UncaughtFailure};
use native_throwable_print_abi::{
    caused, leaf, BorrowedException, Cause, LocalExceptionReadout, PrintStack,
};
use native_throwable_text_abi::Description;
use native_framework::native_trace_client::{trace_begin, trace_end, TAG_NETWORK};
use native_framework::native_xml::serializer::ResolvedSerializer;
use std::error::Error;
use std::ffi::c_void;
use std::io;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, Weak};

const CONNECTIVITY_INTERNAL: &str = "android.permission.CONNECTIVITY_INTERNAL";
const OBSERVE_NETWORK_POLICY: &str = "android.permission.OBSERVE_NETWORK_POLICY";
const NETWORK_STACK: &str = "android.permission.NETWORK_STACK";
const MAINLINE_NETWORK_STACK: &str = "android.permission.MAINLINE_NETWORK_STACK";
const CONNECTIVITY_USE_RESTRICTED_NETWORKS: &str =
    "android.permission.CONNECTIVITY_USE_RESTRICTED_NETWORKS";
const MANAGE_NETWORK_POLICY: &str = "android.permission.MANAGE_NETWORK_POLICY";
const TAG: &str = "NetworkPolicy";
const NETWORK_FIREWALL_SERVICE_TYPE: i32 = 6;
const DATA_SAVER_SERVICE_TYPE: i32 = 10;
const GLOBAL_ALERT: &str = "globalAlert";
const POWER_SAVE_WHITELIST_CHANGED: &str = "android.os.action.POWER_SAVE_WHITELIST_CHANGED";
const CONNECTIVITY_CHANGED: &str = "android.net.conn.CONNECTIVITY_CHANGE";
const PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const UID_REMOVED: &str = "android.intent.action.UID_REMOVED";
const USER_ADDED: &str = "android.intent.action.USER_ADDED";
const USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const SNOOZE_WARNING: &str = "com.android.server.net.action.SNOOZE_WARNING";
const SNOOZE_RAPID: &str = "com.android.server.net.action.SNOOZE_RAPID";
const WIFI_CONFIGURED_NETWORKS_CHANGED: &str = "android.net.wifi.CONFIGURED_NETWORKS_CHANGE";
const CARRIER_CONFIG_CHANGED: &str = "android.telephony.action.CARRIER_CONFIG_CHANGED";

/// Original construction/Context/Binder failure without a lossy String projection.
pub type NetworkPolicyStartError = Box<dyn Error + Send + Sync>;

/// The core-recovery profile alone defers the DevicePolicy admin task; normal products wait.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkPolicyAdminWaitMode {
    /// API-34 feature check followed by the original ten-second admin latch wait.
    Original,
    /// Diagnostic-only: DevicePolicy was explicitly deferred by SystemServer. This does not
    /// complete admin data, grant policy readiness, or alter any normal-product behavior.
    CoreRecoveryDevicePolicyDeferred,
}
fn original_null(name: &'static str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Other,
        format!("NetworkPolicy missing {name}"),
    )
}
fn original_unfinished(name: &'static str) -> native_framework::native_handler_runtime::CallbackFailure {
    native_framework::native_handler_runtime::CallbackFailure::new(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("NetworkPolicy {name} is unfinished"),
    ))
}
fn null_callback_failure() -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(
        Status::new_exception_str(ExceptionCode::NULL_POINTER, None::<&str>))
}

fn log_nms_illegal_state(status: &Status, message: &str)
    -> Result<(), CallbackFailure> {
    if let Some(source) = native_framework::native_binder_death::proxy::uncaught_exception(status) {
        unsafe { native_framework::native_log_wtf::wtf_exception(native_framework::native_log_wtf::SYSTEM, TAG,
            message, Cause {
                context: source.error.payload,
                release: source.error.destroy,
                describe: source.error.describe,
                print_stack: source.print_stack,
                readout: source.readout,
            }) }.map(|_| ()).map_err(CallbackFailure::new)
    } else {
        // The producer did not supply a printable Throwable lease. Keep its available
        // Status text, but still let a Log.wtf write/report failure escape this catch.
        native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM, TAG,
            &format!("{message}\nCaused by: {status}"))
            .map(|_| ()).map_err(CallbackFailure::new)
    }
}

// The legacy DeviceIdle rules core and Production must reach the *same* NMS Binder. This
// adapter belongs to NPMS, not to Host; NMS retains firewall authority and its rule cache.
struct NetworkManagementFirewall {
    service: Strong<dyn NetworkManagementPolicy>,
    logger: Arc<PolicyLogger>,
}
impl NetworkPolicyFirewall for NetworkManagementFirewall {
    fn set_uid_firewall_rule(&self, chain: i32, uid: i32, rule: i32) -> Result<bool, CallbackFailure> {
        match self.service.set_firewall_uid_rule(chain, uid, rule) {
            Ok(()) => {
                self.logger.uid_firewall_rule_changed(chain, uid, rule);
                Ok(true)
            }
            Err(status) if status.exception_code() == ExceptionCode::ILLEGAL_STATE => {
                log_nms_illegal_state(&status, "problem setting firewall uid rules")?;
                Ok(false)
            }
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => Ok(false),
            Err(status) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)),
        }
    }
}

// This is the original `new IllegalStateException(message[, InterruptedException])` throw
// site, not a string-only CallbackFailure. CountDownLatch already owns the cause readout.
fn ready_illegal_state(message: &str, source: Option<UncaughtFailure>) -> CallbackFailure {
    extern "C" {
        fn native_stack_trace_capture() -> *mut c_void;
    }
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8("java.lang.IllegalStateException", Some(message));
    let (root, destroy, print_stack, leaf_view, root_view, get_cause) = if let Some(source) = source
    {
        (
            unsafe {
                caused::native_throwable_caused_create(
                    description,
                    trace,
                    Cause {
                        context: source.error.payload,
                        release: source.error.destroy,
                        describe: source.error.describe,
                        print_stack: source.print_stack,
                        readout: source.readout,
                    },
                )
            },
            caused::native_throwable_caused_release as unsafe extern "C" fn(*mut c_void),
            caused::native_throwable_caused_print as PrintStack,
            None,
            Some(caused::native_throwable_caused_root_view as native_throwable_print_abi::LeafView),
            Some(caused::native_throwable_caused_get_cause as native_throwable_print_abi::GetCause),
        )
    } else {
        (
            unsafe { leaf::native_throwable_leaf_create(description, trace) },
            leaf::native_throwable_leaf_release as unsafe extern "C" fn(*mut c_void),
            leaf::native_throwable_leaf_print as PrintStack,
            Some(leaf::native_throwable_leaf_view as native_throwable_print_abi::LeafView),
            None,
            None,
        )
    };
    let error = UncaughtFailure {
        error: Failure {
            payload: root,
            destroy: Some(destroy),
            describe: None,
        },
        thread_death: false,
        print_stack: Some(print_stack),
        readout: BorrowedException {
            context: root,
            operations: LocalExceptionReadout { print_no_args: None,
                describe: None,
                print_stack: Some(print_stack),
                leaf_view,
                root_view,
                get_cause,
                unknown_host: false,
                dead_system: false,
                java_error: false,
                thread_death: false,
                runtime_exception: true,
            },
        },
    };
    unsafe { CallbackFailure::from_uncaught(error) }
}

struct Core {
    context: NativeApplicationContext,
    #[allow(dead_code)] // The same ActivityThread registers the original nine Context filters.
    activity_thread: Arc<NativeSystemActivityThread>,
    owner: Arc<NativeNetworkPolicyDeviceIdleOwner>,
    #[allow(dead_code)] // Used by the paired NMS metered methods and later logger consumers.
    logger: Arc<PolicyLogger>,
    _activity_manager: SpIBinder,
    network_management: Strong<dyn NetworkManagementPolicy>,
    _package_manager: Option<SpIBinder>,
    clock: BestClock,
    power_whitelist_manager: NativeContextPowerWhitelistManager,
    admin_wait_mode: NetworkPolicyAdminWaitMode,
    admin_wait_was_deferred: AtomicBool,
    settings: NativeNetworkPolicySettingsClient,
    #[allow(dead_code)] // Retains the original LocalService for the paired DATA_SAVER tail.
    power_manager_internal: Mutex<Option<Arc<PowerManagerInternal>>>,
    #[allow(dead_code)] // Registration retains the direct ContentObserver Binder identity.
    restricted_observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    #[allow(dead_code)] // Drops/unregisters with this NPMS owner.
    restricted_registration: Mutex<Option<ContentObserverRegistration>>,
    // Context/LoadedApk retains the distinct receiver identities in original registration
    // order. The snooze receiver contributes two filters to one of these identities.
    #[allow(dead_code)] // Retains registrations through the NPMS owner lifetime.
    receiver_registrations: Mutex<Vec<NativeRegisteredReceiver>>,
    #[allow(dead_code)] // Retains the same callback identity given to ConnectivityManager.
    network_callback: Mutex<Option<NetworkCallbackHandle>>,
    #[allow(dead_code)] // AppStandbyInternal also retains this original listener object.
    #[cfg(not(native_services_image))]
    app_idle_listener: Mutex<Option<AppIdleStateChangeListener>>,
    #[cfg(native_services_image)]
    app_idle_listener: Mutex<Option<Arc<PolicyAppIdleListener>>>,
    #[allow(dead_code)] // TelephonyRegistryManager keys registration by this object identity.
    subscriptions_listener: Mutex<Option<OnSubscriptionsChangedListener>>,
    #[allow(dead_code)] // Original constructor assignments; later idle policy callbacks consume.
    usage_stats_internal: Mutex<Option<crate::native_usage_stats_internal_client::UsageStatsInternal>>,
    #[allow(dead_code)] // Original constructor assignment; listener registration is in gated tail.
    #[cfg(not(native_services_image))]
    app_standby_internal: Mutex<Option<AppStandbyInternal>>,
    #[cfg(native_services_image)]
    app_standby_internal: Mutex<Option<Arc<NativeAppStandbyNetworkPolicyOwner>>>,
    #[allow(dead_code)] // Original constructor assignment; UID observer registration is in gated tail.
    activity_manager_internal: Mutex<Option<ActivityManagerInternal>>,
    user_manager: Option<NativeContextUserManager>,
    _carrier_config_manager: NativeContextCarrierConfigManager,
    _uid_thread: ServiceThread,
    _uid_handler: native_framework::native_handler_runtime::Handler,
    uid_events: TypedHandler<UidEvent>,
    uid_callback_infos: Mutex<std::collections::BTreeMap<i32, Arc<Mutex<UidStateCallbackInfo>>>>,
    policy_file: Mutex<AtomicFile>,
    _appops: Option<NativeContextAppOpsManager>,
    _deps_network_stats: NativeContextNetworkStatsManager,
    _network_stats: NativeContextNetworkStatsManager,
    #[allow(dead_code)] // Paired after the still-gated global-rule update in initService.
    stats_callback: Mutex<Option<Arc<UsageCallback>>>,
    #[allow(dead_code)] // Read by the original rapid-blame and total-bytes paths after callback.
    stats_callback_received: AtomicBool,
    multipath: MultipathPolicyTracker,
    connectivity_manager: Mutex<Option<NativeContextConnectivityManager>>,
    // Original mMeteredIfacesLock is distinct from both service rule monitors. UTF-16 retains
    // Java String identity even for a Binder-supplied unpaired surrogate.
    metered_ifaces: Mutex<BTreeSet<Option<Vec<u16>>>>,
    init_handler: TypedHandler<InitEvent>,
    limit_handler: TypedHandler<LimitEvent>,
    persist_handler: TypedHandler<PersistThresholdEvent>,
}

#[derive(Clone, Copy)]
enum ReceiverKind { Whitelist, Connectivity, Package, UidRemoved, User,
    Snooze, Wifi, CarrierConfig }
struct PolicyReceiver(Weak<Core>, ReceiverKind);
impl NativeBroadcastReceiver for PolicyReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let Some(core) = self.0.upgrade() else { return Ok(()); };
        let intent = &delivery.intent;
        let result = match self.1 {
            ReceiverKind::Whitelist => {
                let _uid_rules = core.owner.inner.uid_rules_monitor.enter();
                core.update_power_save_whitelist_ul()?;
                core.update_rules_for_restrict_power_ul()?;
                core.update_rules_for_app_idle_ul()
            }
            ReceiverKind::Package if intent.extra_uid.unwrap_or(-1) == -1 => Ok(()),
            ReceiverKind::UidRemoved if intent.extra_uid.unwrap_or(-1) == -1 => Ok(()),
            ReceiverKind::User if intent.extra_user_handle.unwrap_or(-1) == -1 => Ok(()),
            ReceiverKind::CarrierConfig if intent.extra_subscription_index.is_none() => Ok(()),
            ReceiverKind::Snooze if intent.action.as_deref() != Some(SNOOZE_WARNING)
                && intent.action.as_deref() != Some(SNOOZE_RAPID) => Ok(()),
            ReceiverKind::Package if intent.action.as_deref() != Some(PACKAGE_ADDED) => Ok(()),
            ReceiverKind::User if intent.action.as_deref() != Some(USER_ADDED)
                && intent.action.as_deref() != Some(USER_REMOVED) => Ok(()),
            // Keep the actual AMS registration and callback entry. No event is reported as
            // successfully handled until its original state/persistence consumer is paired.
            ReceiverKind::Connectivity => Err(original_unfinished("CONNECTIVITY_ACTION updateNetworksInternal")),
            ReceiverKind::Package => Err(original_unfinished("PACKAGE_ADDED updateRestrictionRulesForUidUL")),
            ReceiverKind::UidRemoved => Err(original_unfinished("UID_REMOVED onUidDeletedUL/writePolicyAL")),
            ReceiverKind::User => Err(original_unfinished("USER_ADDED/REMOVED global rules")),
            ReceiverKind::Snooze => Err(original_unfinished("SNOOZE_WARNING/RAPID performSnooze")),
            ReceiverKind::Wifi => Err(original_unfinished("CONFIGURED_NETWORKS_CHANGED upgradeWifiMeteredOverride")),
            ReceiverKind::CarrierConfig => Err(original_unfinished("CARRIER_CONFIG_CHANGED updateSubscriptions")),
        };
        result.map_err(ReceiverCallbackError::from)
    }
}

struct PolicyNetworkCallback(Weak<Core>);
impl NetworkCallback for PolicyNetworkCallback {
    fn on_available(&self, _network: Network) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_capabilities_changed(&self, _network: Network,
        _capabilities: NetworkCapabilities) -> Result<(), CallbackFailure> {
        let Some(_core) = self.0.upgrade() else { return Ok(()); };
        Err(original_unfinished("NetworkCallback capabilities/updateNetworkRulesNL"))
    }
    fn on_lost(&self, _network: Network) -> Result<(), CallbackFailure> {
        // Without a completed capabilities/link-properties callback there can be no retained
        // mNetworkToIfaces entry to remove. The nonempty network path remains gated above.
        Ok(())
    }
}

struct PolicyAppIdleListener(Weak<Core>);
impl AppIdleListener for PolicyAppIdleListener {
    fn on_app_idle_state_changed(&self, package: &str, user: i32, idle: bool,
        _bucket: i32, _reason: i32) -> Result<(), CallbackFailure> {
        let Some(core) = self.0.upgrade() else { return Ok(()); };
        let manager = core.context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(null_callback_failure)?;
        // This existing ApplicationPackageManager body is the identical original
        // getPackageUidAsUser(MATCH_UNINSTALLED_PACKAGES) overload. Only its
        // successful negative UID (NameNotFoundException) is caught here; every
        // actual Binder/runtime failure keeps its typed original carrier.
        let Some(uid) = manager.app_standby_battery_stats_uid(Some(package), user)? else {
            return Ok(());
        };
        let _uid_rules = core.owner.inner.uid_rules_monitor.enter();
        core.logger.app_idle_state_changed(uid, idle);
        core.update_rule_for_app_idle_ul(uid, -1)?;
        core.update_rules_for_power_restrictions_ul(uid)
    }
    fn on_parole_state_changed(&self, paroled: bool) -> Result<(), CallbackFailure> {
        let Some(core) = self.0.upgrade() else { return Ok(()); };
        let _uid_rules = core.owner.inner.uid_rules_monitor.enter();
        core.logger.parole_state_changed(paroled);
        core.update_rules_for_app_idle_parole_ul()
    }
}

struct PersistThresholdEvent {
    core: Weak<Core>,
    lowest_rule: i64,
}
struct PersistThresholdDispatcher;
impl TypedEventDispatcher<PersistThresholdEvent> for PersistThresholdDispatcher {
    fn dispatch(&self, event: PersistThresholdEvent) {
        self.try_dispatch(event).expect("NetworkPolicy advisePersistThreshold callback failed");
    }
    fn try_dispatch(&self, event: PersistThresholdEvent) -> Result<(), CallbackFailure> {
        let Some(core) = event.core.upgrade() else { return Ok(()); };
        // Handler MSG_ADVISE_PERSIST_THRESHOLD uses Java long division toward zero.
        core._network_stats.set_default_global_alert(event.lowest_rule / 1000)
    }
}

struct InitEvent {
    core: Arc<Core>,
    complete: Arc<CountDownLatch>,
    alert_observer: SpIBinder,
    uid_observer: SpIBinder,
}

struct UidStateCallbackInfo {
    uid: i32,
    proc_state: i32,
    proc_state_seq: i64,
    capability: i32,
    is_pending: bool,
}
enum UidEventKind { StateChanged(Arc<Mutex<UidStateCallbackInfo>>), Gone(i32) }
struct UidEvent { core: Arc<Core>, kind: UidEventKind }
struct UidDispatcher;
impl TypedEventDispatcher<UidEvent> for UidDispatcher {
    fn dispatch(&self, event: UidEvent) {
        self.try_dispatch(event).expect("NetworkPolicy UID callback failed");
    }
    fn try_dispatch(&self, event: UidEvent) -> Result<(), CallbackFailure> {
        let core = event.core;
        match event.kind {
            UidEventKind::StateChanged(info) => core.handle_uid_changed(&info),
            UidEventKind::Gone(uid) => core.handle_uid_gone(uid),
        }
    }
}

struct PolicyUidObserver(Arc<Core>);
impl RawUidObserverCallbacks for PolicyUidObserver {
    fn on_uid_state_changed(&self, uid: i32, proc_state: i32, proc_state_seq: i64,
        capability: i32) -> binder::Result<()> {
        let mut infos = super::lock(&self.0.uid_callback_infos);
        let reference = infos.entry(uid).or_insert_with(|| Arc::new(Mutex::new(UidStateCallbackInfo {
            uid: 0, proc_state: 20, proc_state_seq: -1, capability: 0, is_pending: false,
        })));
        let mut info = super::lock(reference);
        if info.proc_state_seq == -1 || proc_state_seq > info.proc_state_seq {
            info.uid = uid;
            info.proc_state = proc_state;
            info.proc_state_seq = proc_state_seq;
            info.capability = capability;
        }
        if !info.is_pending {
            let event = UidEvent { core: Arc::clone(&self.0),
                kind: UidEventKind::StateChanged(Arc::clone(reference)) };
            match self.0.uid_events.send(event,
                MessageOptions { what: 100, ..MessageOptions::default() }) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {},
                Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                    return Err(native_framework::native_binder_death::failure::callback_failure_to_status(error)),
                Err(error) => return Err(native_framework::native_binder_death::failure::callback_failure_to_status(
                    CallbackFailure::new(error))),
            }
            info.is_pending = true;
        }
        Ok(())
    }
    fn on_uid_gone(&self, uid: i32, _disabled: bool) -> binder::Result<()> {
        let event = UidEvent { core: Arc::clone(&self.0), kind: UidEventKind::Gone(uid) };
        match self.0.uid_events.send(event,
            MessageOptions { what: 101, ..MessageOptions::default() }) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                Err(native_framework::native_binder_death::failure::callback_failure_to_status(error)),
            Err(error) => Err(native_framework::native_binder_death::failure::callback_failure_to_status(
                CallbackFailure::new(error))),
        }
    }
}

struct LimitEvent {
    core: Arc<Core>,
    iface: Option<Vec<u16>>,
}

struct LimitDispatcher;
impl TypedEventDispatcher<LimitEvent> for LimitDispatcher {
    fn dispatch(&self, event: LimitEvent) {
        self.try_dispatch(event).expect("NetworkPolicy limitReached callback failed");
    }

    fn try_dispatch(&self, event: LimitEvent) -> Result<(), CallbackFailure> {
        event.core.handle_limit_reached(event.iface)
    }
}

unsafe extern "C" fn release_alert_core(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Core>>()));
}

unsafe extern "C" fn alert_limit_reached(
    context: *mut c_void,
    name: *const u16,
    name_len: usize,
    iface: *const u16,
    iface_len: usize,
    output: *mut c_void,
    complete: ObserverComplete,
) {
    let core = &*context.cast::<Arc<Core>>();
    let name = (!name.is_null()).then(|| std::slice::from_raw_parts(name, name_len));
    let iface = (!iface.is_null()).then(|| std::slice::from_raw_parts(iface, iface_len).to_vec());
    match core.on_limit_reached(name, iface) {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}

static ALERT_OBSERVER_LOCAL: BaseNetworkObserverLocal = BaseNetworkObserverLocal {
    limit_reached: alert_limit_reached,
};

struct NetworkFirewallListener { core: Weak<Core> }
impl LowPowerModeListener for NetworkFirewallListener {
    fn on_low_power_mode_changed(&self, state: LowPowerState) -> Result<(), CallbackFailure> {
        let Some(core) = self.core.upgrade() else { return Ok(()); };
        let _uid_rules = core.owner.inner.uid_rules_monitor.enter();
        let changed = {
            let mut current = super::lock(&core.owner.inner.state);
            if current.restrict_power == state.battery_saver_enabled { false }
            else { current.restrict_power = state.battery_saver_enabled; true }
        };
        if changed {
            return Err(original_unfinished("PowerManager NETWORK_FIREWALL updateRulesForRestrictPowerUL"));
        }
        Ok(())
    }
}

struct DataSaverListener { core: Weak<Core> }
impl LowPowerModeListener for DataSaverListener {
    fn on_low_power_mode_changed(&self, state: LowPowerState) -> Result<(), CallbackFailure> {
        let Some(core) = self.core.upgrade() else { return Ok(()); };
        let _uid_rules = core.owner.inner.uid_rules_monitor.enter();
        let changed = {
            let mut current = super::lock(&core.owner.inner.state);
            if current.restrict_background_low_power_mode == state.battery_saver_enabled { false }
            else {
                current.restrict_background_low_power_mode = state.battery_saver_enabled;
                true
            }
        };
        if changed {
            return Err(original_unfinished("DATA_SAVER updateRestrictBackgroundByLowPowerModeUL"));
        }
        Ok(())
    }
}

struct InitDispatcher;
impl TypedEventDispatcher<InitEvent> for InitDispatcher {
    fn dispatch(&self, event: InitEvent) {
        self.try_dispatch(event)
            .expect("NetworkPolicy initService callback failed");
    }

    fn try_dispatch(&self, event: InitEvent) -> Result<(), CallbackFailure> {
        event.core.init_service(&event.complete, &event.alert_observer,
            &event.uid_observer)
    }
}

impl Core {
    fn activity_manager_internal(&self)
        -> Result<ActivityManagerInternal,
            CallbackFailure> {
        super::lock(&self.activity_manager_internal).clone().ok_or_else(null_callback_failure)
    }

    fn handle_uid_changed(&self, reference: &Arc<Mutex<UidStateCallbackInfo>>)
        -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("onUidStateChanged"));
        let result = (|| {
            let (uid, proc_state, capability, updated) = {
                let _uid_rules = self.owner.inner.uid_rules_monitor.enter();
                let (uid, proc_state, sequence, capability) = {
                    let _infos = super::lock(&self.uid_callback_infos);
                    let mut info = super::lock(reference);
                    info.is_pending = false;
                    (info.uid, info.proc_state, info.proc_state_seq, info.capability)
                };
                self.logger.uid_state_changed(uid, proc_state, sequence, capability);
                let updated = self.update_uid_state_ul(uid, proc_state, sequence, capability)?;
                self.activity_manager_internal()?.notify_network_policy_rules_updated(uid, sequence);
                (uid, proc_state, capability, updated)
            };
            if updated {
                self.update_network_stats(uid, super::allowed_background_state(proc_state, capability))?;
            }
            Ok(())
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn handle_uid_gone(&self, uid: i32) -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("onUidGone"));
        let result = (|| {
            let updated = {
                let _uid_rules = self.owner.inner.uid_rules_monitor.enter();
                self.remove_uid_state_ul(uid)?
            };
            if updated { self.update_network_stats(uid, false)?; }
            Ok(())
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn update_network_stats(&self, uid: i32, foreground: bool) -> Result<(), CallbackFailure> {
        if native_framework::native_trace_client::is_tag_enabled(TAG_NETWORK) {
            trace_begin(TAG_NETWORK, Some(&format!("updateNetworkStats: {uid}/{}",
                if foreground { "F" } else { "B" })));
        }
        let result = self._network_stats.note_uid_foreground(uid, foreground);
        trace_end(TAG_NETWORK);
        result
    }

    fn update_uid_state_ul(&self, uid: i32, proc_state: i32, proc_state_seq: i64,
        capability: i32) -> Result<bool, CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("updateUidStateUL"));
        let result = (|| {
            let old = super::lock(&self.owner.inner.state).uid_states.get(&uid).copied();
            if old.map_or(false, |old| proc_state_seq < old.proc_state_seq) {
                if self.logger.is_verbose_enabled() {
                    let old = old.expect("original nonnull older-state branch");
                    native_framework::native_log_output::verbose(
                        native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Ignoring older uid state updates; uid={uid},procState={},seq={proc_state_seq},cap={capability},oldUidState={{procState={},seq={},cap={}}}",
                            native_framework::native_activity_manager_framework::proc_state_to_string(proc_state),
                            native_framework::native_activity_manager_framework::proc_state_to_string(old.proc_state),
                            old.proc_state_seq,
                            native_framework::native_activity_manager_framework::capabilities_summary(old.capability)));
                }
                return Ok(false);
            }
            if old.map_or(false, |old| old.proc_state == proc_state && old.capability == capability) {
                return Ok(false);
            }
            let new = super::RecordedUidState { proc_state, proc_state_seq, capability };
            super::lock(&self.owner.inner.state).uid_states.insert(uid, new);
            if super::allowed_background(old) != super::allowed_background(Some(new)) {
                self.update_rules_for_data_usage_restrictions_ul(uid)?;
            }
            let power_changed = super::allowed_power(old) != super::allowed_power(Some(new));
            if power_changed {
                self.update_rule_for_app_idle_ul(uid, proc_state)?;
                if super::lock(&self.owner.inner.state).device_idle_mode {
                    self.update_rule_for_power_save_uid_ul(uid, super::FIREWALL_CHAIN_DOZABLE)?;
                }
                if super::lock(&self.owner.inner.state).restrict_power {
                    self.update_rule_for_power_save_uid_ul(uid, super::FIREWALL_CHAIN_POWERSAVE)?;
                }
                self.update_rules_for_power_restrictions_with_state_ul(uid, proc_state)?;
            }
            if super::lock(&self.owner.inner.state).low_power_standby_active
                && super::allowed_top(old) != super::allowed_top(Some(new)) {
                if !power_changed {
                    self.update_rules_for_power_restrictions_with_state_ul(uid, proc_state)?;
                }
                self.update_rule_for_low_power_standby_ul(uid)?;
            }
            Ok(true)
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn remove_uid_state_ul(&self, uid: i32) -> Result<bool, CallbackFailure> {
        let old = super::lock(&self.owner.inner.state).uid_states.remove(&uid);
        let Some(old) = old else { return Ok(false); };
        if super::allowed_background(Some(old)) {
            self.update_rules_for_data_usage_restrictions_ul(uid)?;
        }
        if super::lock(&self.owner.inner.state).device_idle_mode {
            self.update_rule_for_power_save_uid_ul(uid, super::FIREWALL_CHAIN_DOZABLE)?;
        }
        if super::lock(&self.owner.inner.state).restrict_power {
            self.update_rule_for_power_save_uid_ul(uid, super::FIREWALL_CHAIN_POWERSAVE)?;
        }
        self.update_rules_for_power_restrictions_ul(uid)?;
        if super::lock(&self.owner.inner.state).low_power_standby_active {
            self.update_rule_for_low_power_standby_ul(uid)?;
        }
        Ok(true)
    }

    fn uid_foreground_ul(&self, uid: i32, background: bool) -> bool {
        let old = super::lock(&self.owner.inner.state).uid_states.get(&uid).copied();
        if if background { super::allowed_background(old) } else { super::allowed_power(old) } {
            return true;
        }
        let infos = super::lock(&self.uid_callback_infos);
        if let Some(reference) = infos.get(&uid) {
            let info = super::lock(reference);
            if info.is_pending && info.proc_state_seq >= old.map_or(-1, |old| old.proc_state_seq) {
                return if background { super::allowed_background_state(info.proc_state, info.capability) }
                    else { super::allowed_power_state(info.proc_state, info.capability) };
            }
        }
        false
    }

    fn uid_idle_ul(&self, uid: i32, proc_state: i32) -> Result<bool, CallbackFailure> {
        if proc_state != -1 && proc_state <= 3 { return Ok(false); }
        if super::lock(&self.owner.inner.state).app_idle_temp_allowlist_uids.contains(&uid) {
            return Ok(false);
        }
        let packages = self.context.package_manager().map_err(
            native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(null_callback_failure)?
            .packages_for_uid(uid).map_err(|status| {
                let status = if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_framework::native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                native_framework::native_binder_death::failure::status_to_callback_failure(status)
            })?;
        for package in packages.into_iter().flatten() {
            if !self.owner.inner.dependencies.usage_stats.is_app_idle(&package, uid, uid / 100_000)
                .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn set_uid_firewall_rule_ul(&self, chain: i32, uid: i32, rule: i32)
        -> Result<(), CallbackFailure> {
        if native_framework::native_trace_client::is_tag_enabled(TAG_NETWORK) {
            trace_begin(TAG_NETWORK, Some(&format!("setUidFirewallRuleUL: {chain}/{uid}/{rule}")));
        }
        let result = (|| {
            {
                let mut state = super::lock(&self.owner.inner.state);
                let rules = match chain {
                    super::FIREWALL_CHAIN_STANDBY => &mut state.standby_rules,
                    super::FIREWALL_CHAIN_DOZABLE => &mut state.dozable_rules,
                    super::FIREWALL_CHAIN_POWERSAVE => &mut state.powersave_rules,
                    5 => &mut state.low_power_standby_rules,
                    _ => unreachable!("original individual power chain"),
                };
                // Original SparseIntArray.put retains even FIREWALL_RULE_DEFAULT.
                // Its SDK-sandbox NMS call does not publish another NPMS map entry.
                rules.insert(uid, rule);
            }
            if self.owner.inner.firewall.set_uid_firewall_rule(chain, uid, rule)?
                && super::is_application_uid(uid) {
                self.owner.inner.firewall.set_uid_firewall_rule(chain,
                    uid.saturating_add(10_000), rule)?;
            }
            Ok(())
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn update_rule_for_app_idle_ul(&self, uid: i32, proc_state: i32)
        -> Result<(), CallbackFailure> {
        if !self.uid_valid_for_denylist_ul(uid)? { return Ok(()); }
        if native_framework::native_trace_client::is_tag_enabled(TAG_NETWORK) {
            trace_begin(TAG_NETWORK, Some(&format!("updateRuleForAppIdleUL: {uid}")));
        }
        let result = (|| {
            let temporary = super::lock(&self.owner.inner.state)
                .temporary_app_ids.contains(&super::app_id(uid));
            let deny = !temporary && self.uid_idle_ul(uid, proc_state)? && !self.uid_foreground_ul(uid, false);
            self.set_uid_firewall_rule_ul(super::FIREWALL_CHAIN_STANDBY, uid, if deny { 2 } else { 0 })?;
            if self.logger.is_debug_enabled() {
                native_framework::native_log_output::debug_record(
                    native_framework::native_log_output::MAIN, TAG,
                    &if deny { format!("updateRuleForAppIdleUL DENY {uid}") }
                    else { format!("updateRuleForAppIdleUL {uid} to DEFAULT") });
            }
            Ok(())
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn update_rule_for_power_save_uid_ul(&self, uid: i32, chain: i32)
        -> Result<(), CallbackFailure> {
        let (enabled, whitelisted) = {
            let state = super::lock(&self.owner.inner.state);
            (if chain == super::FIREWALL_CHAIN_DOZABLE { state.device_idle_mode } else { state.restrict_power },
                self.owner.is_whitelisted_from_power_save(&state, uid, chain == super::FIREWALL_CHAIN_DOZABLE))
        };
        if !enabled { return Ok(()); }
        let allow = whitelisted || self.uid_foreground_ul(uid, false);
        self.set_uid_firewall_rule_ul(chain, uid, i32::from(allow))
    }

    fn update_rule_for_low_power_standby_ul(&self, uid: i32) -> Result<(), CallbackFailure> {
        if !self.has_internet_permission_ul(uid)? { return Ok(()); }
        let allow = {
            let state = super::lock(&self.owner.inner.state);
            state.uid_states.contains_key(&uid) && state.uid_blocked.get(&uid)
                .copied().unwrap_or_default().effective_blocked_reasons & super::BLOCKED_REASON_LOW_POWER_STANDBY == 0
        };
        self.set_uid_firewall_rule_ul(5, uid, i32::from(allow))
    }

    #[allow(dead_code)] // updateNetworkRulesNL posts this after quota/interface updates.
    fn advise_persist_threshold(self: &Arc<Self>, lowest_rule: i64)
        -> Result<(), CallbackFailure> {
        let event = PersistThresholdEvent { core: Arc::downgrade(self), lowest_rule };
        match self.persist_handler.send(event, MessageOptions { what: 7,
            ..MessageOptions::default() }) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    #[allow(dead_code)] // updateNetworkRulesNL posts this before MSG_ADVISE_PERSIST_THRESHOLD.
    fn dispatch_metered_ifaces_changed(&self) -> Result<(), CallbackFailure> {
        let ifaces = super::lock(&self.metered_ifaces).iter().cloned().collect();
        self.post_policy_event(super::Event::MeteredIfacesChanged(Some(ifaces)), 2)
    }
    // This is the exact two-call try/catch after both policy monitors are released. AMS stores
    // the same mUidObserver Binder before registering it with UidObserverController; NMS's
    // RemoteCallbackList retains the separate mAlertObserver Binder.
    #[allow(dead_code)] // Called after initService's global rule/notification section closes.
    fn register_init_observers(&self, uid_observer: &SpIBinder,
        alert_observer: &SpIBinder) -> Result<(), CallbackFailure> {
        let activity = super::lock(&self.activity_manager_internal)
            .clone().ok_or_else(null_callback_failure)?;
        let register = activity.register_network_policy_uid_observer(uid_observer, 35, 5, "android");
        match register {
            Ok(()) => (),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => return Ok(()),
            Err(error) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
        match self.network_management.register_observer(alert_observer.clone()) {
            Ok(()) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }

    fn receiver_spec(&self, actions: &[&str], scheme: Option<&str>,
        permission: Option<&str>, all_users: bool) -> ReceiverRegistrationSpec {
        let mut filter = IntentFilter::default();
        for action in actions { filter.add_action(*action); }
        if let Some(scheme) = scheme { filter.add_data_scheme(scheme); }
        ReceiverRegistrationSpec {
            filter,
            package_name: self.context.package_name(),
            feature_id: self.context.attribution_tag().map(str::to_owned),
            receiver_id: None,
            required_permission: permission.map(str::to_owned),
            user_id: if all_users { -1 } else { self.context.registration_user_id() },
            flags: 0,
        }
    }

    fn register_policy_receiver(self: &Arc<Self>, kind: ReceiverKind,
        actions: &[&str], scheme: Option<&str>, permission: Option<&str>, all_users: bool)
        -> Result<(), CallbackFailure> {
        let spec = self.receiver_spec(actions, scheme, permission, all_users);
        let (receiver, _sticky) = self.activity_thread.register_receiver_on_handler(
            Box::new(PolicyReceiver(Arc::downgrade(self), kind)), spec,
            &self.owner.inner.base_handler).map_err(CallbackFailure::new)?;
        super::lock(&self.receiver_registrations).push(receiver);
        Ok(())
    }

    fn register_snooze_receiver(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let first = self.receiver_spec(&[SNOOZE_WARNING], None,
            Some(MANAGE_NETWORK_POLICY), false);
        let (receiver, _sticky) = self.activity_thread.register_receiver_on_handler(
            Box::new(PolicyReceiver(Arc::downgrade(self), ReceiverKind::Snooze)), first,
            &self.owner.inner.base_handler).map_err(CallbackFailure::new)?;
        // LoadedApk uses the same receiver and scheduler identity for both snooze actions.
        let second = receiver.register_filter(self.receiver_spec(&[SNOOZE_RAPID], None,
            Some(MANAGE_NETWORK_POLICY), false));
        super::lock(&self.receiver_registrations).push(receiver);
        second.map_err(CallbackFailure::new)?;
        Ok(())
    }

    fn register_init_receivers_before_usage(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.register_policy_receiver(ReceiverKind::Whitelist,
            &[POWER_SAVE_WHITELIST_CHANGED], None, None, false)?;
        self.register_policy_receiver(ReceiverKind::Connectivity,
            &[CONNECTIVITY_CHANGED], None, Some(NETWORK_STACK), false)?;
        self.register_policy_receiver(ReceiverKind::Package,
            &[PACKAGE_ADDED], Some("package"), None, true)?;
        self.register_policy_receiver(ReceiverKind::UidRemoved,
            &[UID_REMOVED], None, None, true)?;
        self.register_policy_receiver(ReceiverKind::User,
            &[USER_ADDED, USER_REMOVED], None, None, false)
    }

    fn register_init_receivers_after_usage(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.register_snooze_receiver()?;
        self.register_policy_receiver(ReceiverKind::Wifi,
            &[WIFI_CONFIGURED_NETWORKS_CHANGED], None, None, false)?;
        self.register_policy_receiver(ReceiverKind::CarrierConfig,
            &[CARRIER_CONFIG_CHANGED], None, None, false)
    }

    // First operation of updateRulesForGlobalChangeAL(false). This reads each user's real
    // UsageStatsInternal producer (which returns [] when AppStandby is disabled), not a local
    // boot-time empty projection. The full-chain call still reaches the original NMS owner.
    fn update_rules_for_app_idle_ul(&self) -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("updateRulesForAppIdleUL"));
        let result = (|| {
            let users = self.user_manager.as_ref()
                .ok_or_else(|| original_unfinished("updateRulesForAppIdleUL UserManager null"))?
                .users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            let usage = super::lock(&self.usage_stats_internal).clone()
                .ok_or_else(|| original_unfinished("updateRulesForAppIdleUL UsageStatsInternal null"))?;
            let mut rules = std::collections::BTreeMap::new();
            {
                let mut state = super::lock(&self.owner.inner.state);
                state.standby_rules.clear();
            }
            for user in users.into_iter().rev() {
                for uid in usage.get_idle_uids_for_user(user.id)? {
                    let temp_allowlisted = super::lock(&self.owner.inner.state)
                        .temporary_app_ids.contains(&super::app_id(uid));
                    let allowed = if temp_allowlisted { false }
                        else { self.has_internet_permission_ul(uid)? };
                    if allowed && !self.owner.is_uid_foreground(uid)
                        .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))? {
                        rules.insert(uid, 2);
                    }
                }
            }
            super::lock(&self.owner.inner.state).standby_rules = rules.clone();
            self.set_firewall_uid_rules_ul(super::FIREWALL_CHAIN_STANDBY, &rules, true)
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn update_rules_for_app_idle_parole_ul(&self) -> Result<(), CallbackFailure> {
        let paroled = super::lock(&self.app_standby_internal).as_ref()
            .ok_or_else(null_callback_failure)?
            .is_in_parole();
        let enable_chain = !paroled;
        let count = super::lock(&self.owner.inner.state).standby_rules.len();
        let mut blocked_uids = std::collections::BTreeMap::new();
        for index in 0..count {
            // Original fixed size/live keyAt: select one UID before any Binder or
            // idle-state call, retaining the original reentrant monitor only.
            let uid = super::lock(&self.owner.inner.state).standby_rules.keys()
                .nth(index).copied();
            let uid = uid.ok_or_else(|| {
                    let message: Vec<u16> = format!("Array index out of range: {index}")
                        .to_utf16_vec();
                    native_framework::native_throwable_sdk::array_index_out_of_bounds_message(
                        Some(&message))
                })?;
            if !self.uid_valid_for_denylist_ul(uid)? { continue; }
            let blocked = super::lock(&self.owner.inner.state).uid_blocked.get(&uid)
                .copied().unwrap_or_default().blocked_reasons;
            if !enable_chain && blocked & !super::BLOCKED_METERED_REASON_MASK == 0 {
                continue;
            }
            let is_idle = !paroled && self.uid_idle_ul(uid, -1)?;
            let deny = if is_idle {
                let temporary = super::lock(&self.owner.inner.state).temporary_app_ids
                    .contains(&super::app_id(uid));
                !temporary && !self.uid_foreground_ul(uid, false)
            } else { false };
            if deny { blocked_uids.insert(uid, 2); }
            super::lock(&self.owner.inner.state).standby_rules
                .insert(uid, if deny { 2 } else { 0 });
            self.update_rules_for_power_restrictions_with_idle_ul(uid, is_idle)?;
        }
        // blockedUids is a local SparseIntArray, NOT the resident standby-rule
        // table. Sandbox insertion mutates only that local before the NMS call.
        self.set_firewall_uid_rules_ul(super::FIREWALL_CHAIN_STANDBY,
            &blocked_uids, false)?;
        self.enable_firewall_chain_ul(super::FIREWALL_CHAIN_STANDBY, enable_chain)
    }

    fn register_network_callback(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let manager = super::lock(&self.connectivity_manager).clone()
            .ok_or_else(null_callback_failure)?;
        let request = NetworkRequestBuilder::new().build();
        let callback = NetworkCallbackHandle::new(Arc::new(
            PolicyNetworkCallback(Arc::downgrade(self))));
        // CM retains this same callback object after registration. Keep NPMS's mNetworkCallback
        // identity across the phase and an eventual unregister.
        *super::lock(&self.network_callback) = Some(callback.clone());
        manager.register_network_callback(&request, &callback)
    }

    fn register_app_idle_listener(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let listener = Arc::new(PolicyAppIdleListener(Arc::downgrade(self)));
        #[cfg(not(native_services_image))]
        let listener = AppIdleStateChangeListener::new(listener);
        {
            let standby = super::lock(&self.app_standby_internal);
            let standby = standby.as_ref().ok_or_else(null_callback_failure)?;
            #[cfg(native_services_image)]
            standby.add_listener(listener.clone());
            #[cfg(not(native_services_image))]
            standby.add_listener(&listener);
        }
        *super::lock(&self.app_idle_listener) = Some(listener);
        let _uid_rules = self.owner.inner.uid_rules_monitor.enter();
        self.update_rules_for_app_idle_parole_ul()
    }

    fn register_subscriptions_listener(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // Context lookup precedes construction of HandlerExecutor and the anonymous listener.
        let manager = self.context.subscription_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let weak = Arc::downgrade(self);
        let listener = OnSubscriptionsChangedListener::new(move || {
            let Some(_core) = weak.upgrade() else { return Ok(()); };
            Err(original_unfinished("OnSubscriptionsChanged updateNetworksInternal"))
        })?;
        *super::lock(&self.subscriptions_listener) = Some(listener.clone());
        manager.add_on_subscriptions_changed_listener_with_handler_executor(
            &self.owner.inner.base_handler, &listener)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn enable_firewall_chain_ul(&self, chain: i32, enabled: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut state = super::lock(&self.owner.inner.state);
            if state.firewall_chain_states.get(&chain) == Some(&enabled) { return Ok(()); }
            // Java updates the chain-state map before calling NMS, even if NMS fails.
            state.firewall_chain_states.insert(chain, enabled);
        }
        match self.network_management.set_firewall_chain_enabled(chain, enabled) {
            Ok(()) => {
                self.logger.firewall_chain_enabled(chain, enabled);
                Ok(())
            },
            Err(error) if error.exception_code() == ExceptionCode::ILLEGAL_STATE => {
                log_nms_illegal_state(&error, "problem enable firewall chain")?;
                Ok(())
            }
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }

    fn set_firewall_uid_rules_ul(&self, chain: i32,
        rules: &std::collections::BTreeMap<i32, i32>, resident_rules: bool)
        -> Result<(), CallbackFailure> {
        // addSdkSandboxUidsIfNeeded mutates the actual SparseIntArray argument.
        // For global updates that argument aliases its resident chain map; the
        // parole callback instead passes an independent blockedUids local.
        let mut complete = rules.clone();
        let sandbox: Vec<_> = complete.iter().filter_map(|(&uid, &rule)|
            super::is_application_uid(uid).then_some((uid.saturating_add(10_000), rule))).collect();
        complete.extend(sandbox);
        if resident_rules {
            let mut state = super::lock(&self.owner.inner.state);
            match chain {
                super::FIREWALL_CHAIN_DOZABLE => state.dozable_rules = complete.clone(),
                super::FIREWALL_CHAIN_STANDBY => state.standby_rules = complete.clone(),
                super::FIREWALL_CHAIN_POWERSAVE => state.powersave_rules = complete.clone(),
                super::FIREWALL_CHAIN_RESTRICTED => state.restricted_rules = complete.clone(),
                _ => (),
            }
        }
        // Java fills arrays at matching indices from size-1 down to zero, so
        // the completed arrays themselves remain in ascending keyAt order.
        let (uids, values): (Vec<i32>, Vec<i32>) = complete.iter()
            .map(|(&uid, &rule)| (uid, rule)).unzip();
        match self.network_management.set_firewall_uid_rules(chain, &uids, &values) {
            Ok(()) => {
                self.logger.firewall_rules_changed(chain, &uids, &values);
                Ok(())
            },
            Err(error) if error.exception_code() == ExceptionCode::ILLEGAL_STATE => {
                log_nms_illegal_state(&error, "problem setting firewall uid rules")?;
                Ok(())
            }
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(()),
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }

    fn update_rules_for_whitelisted_power_save_ul(&self, enabled: bool, chain: i32)
        -> Result<(), CallbackFailure> {
        if !enabled { return self.enable_firewall_chain_ul(chain, false); }
        let users = self.user_manager.as_ref()
            .ok_or_else(|| original_unfinished("power-save rules UserManager null"))?
            .users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let mut rules = std::collections::BTreeMap::new();
        {
            let state = super::lock(&self.owner.inner.state);
            for user in users.into_iter().rev() {
                for app_id in state.temporary_app_ids.iter().chain(state.permanent_app_ids.iter()) {
                    rules.insert(native_framework::native_user_handle::get_uid(user.id, *app_id), 1);
                }
                if chain == super::FIREWALL_CHAIN_POWERSAVE {
                    for app_id in &state.except_idle_app_ids {
                        rules.insert(native_framework::native_user_handle::get_uid(user.id, *app_id), 1);
                    }
                }
            }
            for (&uid, uid_state) in &state.uid_states {
                if uid_state.proc_state != -1 &&
                    (uid_state.proc_state <= 5 || uid_state.capability & (1 << 3) != 0) {
                    rules.insert(uid, 1);
                }
            }
        }
        {
            let mut state = super::lock(&self.owner.inner.state);
            if chain == super::FIREWALL_CHAIN_DOZABLE { state.dozable_rules = rules.clone(); }
            else { state.powersave_rules = rules.clone(); }
        }
        self.set_firewall_uid_rules_ul(chain, &rules, true)?;
        self.enable_firewall_chain_ul(chain, true)
    }

    fn update_rules_for_power_restrictions_ul(&self, uid: i32)
        -> Result<(), CallbackFailure> {
        self.update_rules_for_power_restrictions_with_state_ul(uid, -1)
    }

    fn update_rules_for_power_restrictions_with_state_ul(&self, uid: i32, proc_state: i32)
        -> Result<(), CallbackFailure> {
        // Original overload evaluates isUidIdle before the inner denylist-valid gate.
        let is_idle = self.uid_idle_ul(uid, proc_state)?;
        self.update_rules_for_power_restrictions_with_idle_ul(uid, is_idle)
    }

    fn update_rules_for_power_restrictions_with_idle_ul(&self, uid: i32, is_idle: bool)
        -> Result<(), CallbackFailure> {
        if native_framework::native_trace_client::is_tag_enabled(TAG_NETWORK) {
            trace_begin(TAG_NETWORK, Some(&format!(
                "updateRulesForPowerRestrictionsUL: {uid}/{}", if is_idle { "I" } else { "-" })));
        }
        let result = self.update_rules_for_power_restrictions_inner_ul(uid, is_idle);
        trace_end(TAG_NETWORK);
        result
    }

    fn update_rules_for_power_restrictions_inner_ul(&self, uid: i32, is_idle: bool)
        -> Result<(), CallbackFailure> {
        if !self.uid_valid_for_denylist_ul(uid)? { return Ok(()); }
        let (previous, uid_state) = {
            let state = super::lock(&self.owner.inner.state);
            (state.uid_blocked.get(&uid).copied().unwrap_or_default(),
                state.uid_states.get(&uid).copied())
        };
        let is_foreground = self.uid_foreground_ul(uid, false);
        let is_top = super::allowed_top(uid_state);
        let changed = {
            let mut state = super::lock(&self.owner.inner.state);
            let mut blocked = previous.blocked_reasons & super::BLOCKED_METERED_REASON_MASK;
            if state.restrict_power { blocked |= super::BLOCKED_REASON_BATTERY_SAVER; }
            if state.device_idle_mode { blocked |= super::BLOCKED_REASON_DOZE; }
            if state.low_power_standby_active { blocked |= super::BLOCKED_REASON_LOW_POWER_STANDBY; }
            if is_idle { blocked |= super::BLOCKED_REASON_APP_STANDBY; }
            blocked |= previous.blocked_reasons & super::BLOCKED_REASON_RESTRICTED_MODE;
            let mut allowed = previous.allowed_reasons & super::ALLOWED_METERED_REASON_MASK;
            if uid < 10_000 { allowed |= super::ALLOWED_REASON_SYSTEM; }
            if is_foreground { allowed |= super::ALLOWED_REASON_FOREGROUND; }
            if is_top { allowed |= super::ALLOWED_REASON_TOP; }
            if self.owner.is_whitelisted_from_power_save(&state, uid, true) {
                allowed |= super::ALLOWED_REASON_POWER_SAVE_ALLOWLIST;
            }
            if state.except_idle_app_ids.contains(&super::app_id(uid)) {
                allowed |= super::ALLOWED_REASON_POWER_SAVE_EXCEPT_IDLE_ALLOWLIST;
            }
            allowed |= previous.allowed_reasons & super::ALLOWED_REASON_RESTRICTED_MODE_PERMISSIONS;
            if state.low_power_standby_allowlist_uids.contains(&uid) {
                allowed |= super::ALLOWED_REASON_LOW_POWER_STANDBY_ALLOWLIST;
            }
            let effective = super::effective_blocked_reasons(blocked, allowed);
            state.uid_blocked.insert(uid, super::UidBlockedState {
                blocked_reasons: blocked, allowed_reasons: allowed,
                effective_blocked_reasons: effective,
            });
            (previous.effective_blocked_reasons != effective)
                .then_some((previous.effective_blocked_reasons, effective,
                    super::derive_uid_rules(blocked, allowed, effective)))
        };
        if let Some((old, new, rules)) = changed {
            self.activity_manager_internal()?.on_uid_blocked_reasons_changed(uid, new);
            for (what, event) in [
                (21, super::Event::BlockedReasonsChanged { uid,
                    new_reasons: new, old_reasons: old }),
                (1, super::Event::UidRulesChanged { uid, uid_rules: rules }),
            ] {
                self.post_policy_event(event, what)?;
            }
        }
        Ok(())
    }

    fn update_rules_for_restrict_power_ul(&self) -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("updateRulesForRestrictPowerUL"));
        let result = (|| {
            let (device_idle, restrict_power) = {
                let state = super::lock(&self.owner.inner.state);
                (state.device_idle_mode, state.restrict_power)
            };
            self.update_rules_for_whitelisted_power_save_ul(device_idle,
                super::FIREWALL_CHAIN_DOZABLE)?;
            self.update_rules_for_whitelisted_power_save_ul(restrict_power,
                super::FIREWALL_CHAIN_POWERSAVE)?;
            self.for_each_uid(|uid| self.update_rules_for_power_restrictions_ul(uid))
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn update_rules_for_data_usage_restrictions_ul(&self, uid: i32)
        -> Result<(), CallbackFailure> {
        if !super::is_application_uid(uid) { return Ok(()); }
        if !self.has_internet_permission_ul(uid)? { return Ok(()); }
        let foreground = self.uid_foreground_ul(uid, true);
        let (policy, foreground, restrict_background, admin_restricted) = {
            let state = super::lock(&self.owner.inner.state);
            let admin = state.metered_restricted_packages.get(&(uid / 100_000))
                .map_or(false, |packages| !packages.is_empty());
            (state.uid_policies.get(&uid).copied().unwrap_or(0), foreground,
                state.restrict_background, admin)
        };
        if admin_restricted {
            // The original mMeteredRestrictedUids is a per-user UID set produced from DPM's
            // package names; the older bridge only stores names. Do not treat those names as
            // empty/false until the actual package-to-UID producer is paired.
            return Err(original_unfinished("admin metered restricted package-to-UID projection"));
        }
        let (old_effective, new_effective, old_allowed, new_allowed, uid_rules) = {
            let mut state = super::lock(&self.owner.inner.state);
            let previous = state.uid_blocked.get(&uid).copied().unwrap_or_default();
            let mut blocked = previous.blocked_reasons & !super::BLOCKED_METERED_REASON_MASK;
            if restrict_background { blocked |= super::BLOCKED_METERED_REASON_DATA_SAVER; }
            if policy & 1 != 0 { blocked |= super::BLOCKED_METERED_REASON_USER_RESTRICTED; }
            let mut allowed = previous.allowed_reasons & !super::ALLOWED_METERED_REASON_MASK;
            if uid < 10_000 { allowed |= super::ALLOWED_METERED_REASON_SYSTEM; }
            if foreground { allowed |= super::ALLOWED_METERED_REASON_FOREGROUND; }
            if policy & 4 != 0 { allowed |= super::ALLOWED_METERED_REASON_USER_EXEMPTED; }
            let effective = super::effective_blocked_reasons(blocked, allowed);
            state.uid_blocked.insert(uid, super::UidBlockedState {
                blocked_reasons: blocked, allowed_reasons: allowed,
                effective_blocked_reasons: effective,
            });
            (previous.effective_blocked_reasons, effective, previous.allowed_reasons, allowed,
                if previous.effective_blocked_reasons == effective { 0 }
                else { super::derive_uid_rules(blocked, allowed, effective) })
        };
        if old_effective != new_effective {
            self.activity_manager_internal()?.on_uid_blocked_reasons_changed(uid, new_effective);
            self.post_policy_event(super::Event::BlockedReasonsChanged { uid,
                new_reasons: new_effective, old_reasons: old_effective }, 21)?;
            self.post_policy_event(super::Event::UidRulesChanged { uid, uid_rules }, 1)?;
        }
        let deny = super::BLOCKED_METERED_REASON_ADMIN_DISABLED |
            super::BLOCKED_METERED_REASON_USER_RESTRICTED;
        if (old_effective | new_effective) & deny != 0 {
            self.apply_metered_list(uid, false, new_effective & deny != 0)?;
        }
        let allow = super::ALLOWED_METERED_REASON_FOREGROUND |
            super::ALLOWED_METERED_REASON_USER_EXEMPTED;
        if (old_allowed | new_allowed) & allow != 0 {
            self.apply_metered_list(uid, true, new_allowed & allow != 0)?;
        }
        Ok(())
    }

    fn update_rules_for_restrict_background_ul(&self) -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("updateRulesForRestrictBackgroundUL"));
        let result = self.for_each_uid(|uid| self.update_rules_for_data_usage_restrictions_ul(uid));
        trace_end(TAG_NETWORK);
        result
    }

    fn has_restricted_mode_access(&self, uid: i32) -> Result<bool, CallbackFailure> {
        let service = self._package_manager.as_ref().ok_or_else(null_callback_failure)?;
        for permission in [CONNECTIVITY_USE_RESTRICTED_NETWORKS,
            NETWORK_STACK, MAINLINE_NETWORK_STACK] {
            match NativePackageClient::check_uid_permission_on(service, permission, uid) {
                Ok(0) => return Ok(true),
                Ok(_) => (),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                    return Ok(false),
                Err(error) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
            }
        }
        Ok(false)
    }

    fn update_blocked_reasons_for_restricted_mode_ul(&self, uid: i32)
        -> Result<i32, CallbackFailure> {
        // mIPm is called before entering the original mUidBlockedState monitor. It is not
        // replaced by ActivityManager's permission wrapper, which changes RemoteException.
        let has_access = self.has_restricted_mode_access(uid)?;
        let (old, new, rules) = {
            let mut state = super::lock(&self.owner.inner.state);
            let previous = state.uid_blocked.get(&uid).copied().unwrap_or_default();
            let mut blocked = previous.blocked_reasons;
            let mut allowed = previous.allowed_reasons;
            if state.restricted_networking_mode {
                blocked |= super::BLOCKED_REASON_RESTRICTED_MODE;
            } else {
                blocked &= !super::BLOCKED_REASON_RESTRICTED_MODE;
            }
            if has_access {
                allowed |= super::ALLOWED_REASON_RESTRICTED_MODE_PERMISSIONS;
            } else {
                allowed &= !super::ALLOWED_REASON_RESTRICTED_MODE_PERMISSIONS;
            }
            let effective = super::effective_blocked_reasons(blocked, allowed);
            state.uid_blocked.insert(uid, super::UidBlockedState {
                blocked_reasons: blocked, allowed_reasons: allowed,
                effective_blocked_reasons: effective,
            });
            (previous.effective_blocked_reasons, effective,
                if previous.effective_blocked_reasons == effective { 0 }
                else { super::derive_uid_rules(blocked, allowed, effective) })
        };
        if old != new {
            self.owner.inner.dependencies.activity_manager
                .on_uid_blocked_reasons_changed(uid, new)
                .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
            self.post_policy_event(super::Event::BlockedReasonsChanged { uid,
                new_reasons: new, old_reasons: old }, 21)?;
            self.post_policy_event(super::Event::UidRulesChanged { uid, uid_rules: rules }, 1)?;
        }
        Ok(new)
    }

    fn update_restricted_mode_allowlist_ul(&self) -> Result<(), CallbackFailure> {
        super::lock(&self.owner.inner.state).restricted_rules.clear();
        self.for_each_uid(|uid| {
            let effective = self.update_blocked_reasons_for_restricted_mode_ul(uid)?;
            if effective & super::BLOCKED_REASON_RESTRICTED_MODE == 0 {
                super::lock(&self.owner.inner.state).restricted_rules.insert(uid, 1);
            }
            Ok(())
        })?;
        let (enabled, rules) = {
            let state = super::lock(&self.owner.inner.state);
            (state.restricted_networking_mode, state.restricted_rules.clone())
        };
        if enabled {
            self.set_firewall_uid_rules_ul(super::FIREWALL_CHAIN_RESTRICTED, &rules, true)?;
        }
        self.enable_firewall_chain_ul(super::FIREWALL_CHAIN_RESTRICTED, enabled)
    }

    fn update_notifications_nl(&self) -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("updateNotificationsNL"));
        // mActiveNotifs is empty at the first initService call. The source clears it before
        // reading BestClock even when there are no network policies. Do not substitute wall
        // time: BestClock first tries TimeDetector and only catches DateTimeException.
        let _now = self.clock.millis()
            .map_err(native_framework::native_system_clock_client::NetworkTimeFailure::into_callback_failure)?;
        let state = super::lock(&self.owner.inner.state);
        for _ in state.network_policies.iter().rev() {
            // findRelevantSubIdNL probes the then-current mSubIdToSubscriberId. At the first
            // initService call no subscription listener has run and the Java SparseArray is
            // empty, so even a restored policy returns INVALID_SUBSCRIPTION_ID here. A real
            // future subscription callback must first publish its snapshot; never mistake a
            // nonempty table for this initial, no-notification branch.
            if !state.sub_id_to_subscriber_id.is_empty() {
                return Err(original_unfinished("findRelevantSubIdNL active subscriptions"));
            }
        }
        trace_end(TAG_NETWORK);
        Ok(())
    }

    fn for_each_uid(&self, mut action: impl FnMut(i32) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let users = self.user_manager.as_ref()
            .ok_or_else(|| original_unfinished("forEachUid UserManager null"))?
            .users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let packages = PackageManagerInternal::get()
            .ok_or_else(|| original_unfinished("forEachUid PackageManagerInternal null"))?;
        for user in users {
            // SparseBooleanArray is used only as a per-user membership set. The Package owner
            // invokes each callback in its Settings ArrayMap order from one snapped Computer.
            let mut shared_app_ids = BTreeSet::new();
            packages.for_each_installed_package(user.id, |app_id, has_shared_user| {
                if has_shared_user && !shared_app_ids.insert(app_id) {
                    return Ok(());
                }
                action(native_framework::native_user_handle::get_uid(user.id, app_id))
            })?;
        }
        Ok(())
    }

    // hasInternetPermissionUL queries the constructor-retained mIPm directly. Only a real
    // RemoteException selects conservative true, and that result is not inserted in the cache.
    fn query_internet_permission_ul(&self, uid: i32) -> Result<Option<bool>, CallbackFailure> {
        let service = self._package_manager.as_ref().ok_or_else(null_callback_failure)?;
        match NativePackageClient::check_uid_permission_on(
            service, "android.permission.INTERNET", uid) {
            Ok(result) => Ok(Some(result == 0)),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(None),
            Err(error) => Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
        }
    }

    fn has_internet_permission_ul(&self, uid: i32) -> Result<bool, CallbackFailure> {
        if super::lock(&self.owner.inner.state).internet_permission.get(&uid) == Some(&true) {
            return Ok(true);
        }
        let Some(granted) = self.query_internet_permission_ul(uid)? else { return Ok(true); };
        super::lock(&self.owner.inner.state).internet_permission.insert(uid, granted);
        Ok(granted)
    }

    fn uid_valid_for_denylist_ul(&self, uid: i32) -> Result<bool, CallbackFailure> {
        if uid == 1013 || uid == 1019 { return Ok(true); }
        Ok(super::is_application_uid(uid) && self.has_internet_permission_ul(uid)?)
    }

    #[allow(dead_code)] // Reached after the currently gated global-rule update.
    fn stats_callback(self: &Arc<Self>) -> Arc<UsageCallback> {
        let mut retained = super::lock(&self.stats_callback);
        if let Some(callback) = retained.as_ref() {
            return Arc::clone(callback);
        }
        // The original one callback object is used for both registrations. Its closure cannot
        // strongly own Core because Core owns this callback field throughout service lifetime.
        let weak = Arc::downgrade(self);
        let callback = Arc::new(UsageCallback::new(move |_| {
            let Some(core) = weak.upgrade() else { return Ok(()); };
            core.stats_callback_received.store(true, Ordering::Relaxed);
            let _network_policies = core.owner.inner.network_policies_monitor.enter();
            Err(original_unfinished("StatsCallback updateNetworkRulesNL/updateNetworkEnabledNL/updateNotificationsNL"))
        }));
        *retained = Some(Arc::clone(&callback));
        callback
    }

    #[allow(dead_code)] // Invoked in original receiver/usage registration order after rules.
    fn register_usage_callbacks(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let callback = self.stats_callback();
        let handler = native_framework::native_handler_runtime::HandlerExecutor::new(&self.owner.inner.base_handler);
        let executor: UsageExecutor = Arc::new(move |task: UsageTask| {
            handler.execute_fallible_classified("android.os.Handler", task).map_err(|error| {
                match error {
                    native_framework::native_handler_runtime::HandlerError::CallbackFailed(original) => original,
                    error => CallbackFailure::new(error),
                }
            })
        });
        self._network_stats.register_usage_callback(
            &NetworkTemplate::mobile(), 0, Arc::clone(&executor), &callback)?;
        self._network_stats.register_usage_callback(
            &NetworkTemplate::wifi(), 0, executor, &callback)
    }

    fn on_limit_reached(self: &Arc<Self>, name: Option<&[u16]>, iface: Option<Vec<u16>>)
        -> binder::Result<()> {
        // BaseNetworkObserver is local to system_server. The original NMS FgThread invokes
        // this method directly and its Binder calling identity remains in place here.
        self.enforce_any(&[NETWORK_STACK, MAINLINE_NETWORK_STACK])?;
        if name.map_or(false, |name| GLOBAL_ALERT.encode_utf16().eq(name.iter().copied())) {
            return Ok(());
        }
        let event = LimitEvent { core: Arc::clone(self), iface };
        match self.limit_handler.send(event, MessageOptions { what: 5,
            ..MessageOptions::default() }) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                Err(native_framework::native_binder_death::failure::callback_failure_to_status(error)),
            Err(error) => Err(native_framework::native_binder_death::failure::callback_failure_to_status(
                CallbackFailure::new(error))),
        }
    }

    fn handle_limit_reached(&self, iface: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        if !super::lock(&self.metered_ifaces).contains(&iface) {
            return Ok(());
        }
        // Original Handler MSG_LIMIT_REACHED checks the metered-iface set before calling
        // NetworkStatsManager.forceUpdate; its Service LocalInterface performs the poll on
        // this same NetworkStatsService instance. A later policy refresh is still gated.
        self._network_stats.force_update()?;
        Err(original_unfinished("MSG_LIMIT_REACHED network rules/enabled/notifications"))
    }
    fn set_restrict_background_init_ul(&self, restrict: bool) -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("setRestrictBackgroundUL"));
        let result = (|| {
            let mut state = super::lock(&self.owner.inner.state);
            if state.restrict_background == restrict {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("setRestrictBackgroundUL: already {restrict}"));
                return Ok(());
            }
            // Original assigns before recomputing rules. An unfinished nontrivial branch keeps
            // that assignment; it cannot be replaced by an NMS-only Data Saver toggle.
            state.restrict_background = restrict;
            drop(state);
            Err(original_unfinished("setRestrictBackgroundUL updateRulesForRestrictBackgroundUL"))
        })();
        trace_end(TAG_NETWORK);
        result
    }
    // Original user-list then SystemConfig ArraySet then Context PackageManager lookup order.
    // Every successful UID update is retained if a later package lookup fails.
    fn add_default_restrict_background_allowlist_uids_ul(&self)
        -> Result<bool, CallbackFailure> {
        let users = self.user_manager.as_ref()
            .ok_or_else(|| original_unfinished("NetworkPolicy UserManager null"))?
            .users().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let config = crate::native_system_config::android_system_config()
            .map_err(CallbackFailure::new)?;
        let package_manager = self.context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| original_unfinished("NetworkPolicy Context PackageManager null"))?;
        let packages = config.allow_in_data_usage_save_value_at_order();
        let mut changed = false;
        for user in users {
            for package in &packages {
                let application = package_manager.network_policy_system_application(
                    package, user.id)
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
                let Some((application_uid, privileged)) = application else { continue; };
                if !privileged {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("addDefaultRestrictBackgroundAllowlistUidsUL(): skipping non-privileged app  {package}"));
                    continue;
                }
                let uid = native_framework::native_user_handle::get_uid(user.id, application_uid);
                let revoked = {
                    let mut state = super::lock(&self.owner.inner.state);
                    state.default_restrict_background_allowlist_uids.insert(uid);
                    state.revoked_restrict_background_allowlist_uids.contains(&uid)
                };
                if !revoked {
                    self.apply_restored_uid_policy(uid, 4)?;
                    changed = true;
                }
            }
        }
        Ok(changed)
    }
    fn update_power_save_whitelist_ul(&self) -> Result<(), CallbackFailure> {
        // Java replaces the except-idle map before performing the second Binder call. A failure
        // on that second call must retain the first replacement, not roll back the method.
        let except = self.power_whitelist_manager.get_whitelisted_app_ids(false)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        super::lock(&self.owner.inner.state).except_idle_app_ids = except.into_iter().collect();
        let all = self.power_whitelist_manager.get_whitelisted_app_ids(true)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        super::lock(&self.owner.inner.state).permanent_app_ids = all.into_iter().collect();
        Ok(())
    }

    fn install_restricted_mode_observer(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let resolver = self.context.content_resolver().map_err(|error|
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
        if !self.settings.matches_resolver(&resolver) {
            return Err(original_unfinished("RestrictedModeObserver Context resolver identity"));
        }
        let weak = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_direct_original(
            allocate_content_observer_id(), Arc::new(move |_| {
                let Some(core) = weak.upgrade() else { return Ok(()); };
                let enabled = core.settings.restricted_networking_mode()
                    .map_err(|error| error.into_callback_failure())?;
                let _uid_rules = core.owner.inner.uid_rules_monitor.enter();
                super::lock(&core.owner.inner.state).restricted_networking_mode = enabled;
                core.update_restricted_mode_allowlist_ul()
            }),
        ).map_err(|error| error.into_callback_failure())?;
        *super::lock(&self.restricted_observer) = Some(observer.clone());
        let registration = self.settings.register_restricted_mode_observer(
            native_framework::native_content_adapter::framework_content_service()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?, observer,
            self.context.user_id() as i32,
            self.context.application_target_sdk().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?,
        ).map_err(|error| error.into_callback_failure())?;
        *super::lock(&self.restricted_registration) = registration;
        Ok(())
    }
    fn post_policy_event(&self, event: super::Event, what: i32) -> Result<(), CallbackFailure> {
        match self.owner.inner.handler.send(
            event,
            MessageOptions {
                what,
                ..MessageOptions::default()
            },
        ) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn apply_restored_uid_policy(&self, uid: i32, policy: i32) -> Result<(), CallbackFailure> {
        trace_begin(
            TAG_NETWORK,
            Some(&format!("updateRulesForDataUsageRestrictionsUL: {uid}")),
        );
        let result = (|| {
            let effects = self
                .owner
                .restore_uid_policy_metered_effects(uid, policy,
                    |uid| self.query_internet_permission_ul(uid))?;
            if let Some((old_reasons, new_reasons, uid_rules)) = effects.blocked_change {
                self.owner
                    .inner
                    .dependencies
                    .activity_manager
                    .on_uid_blocked_reasons_changed(uid, new_reasons)
                    .map_err(|error| {
                        CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error))
                    })?;
                self.post_policy_event(
                    super::Event::BlockedReasonsChanged {
                        uid,
                        new_reasons,
                        old_reasons,
                    },
                    21,
                )?;
                self.post_policy_event(super::Event::UidRulesChanged { uid, uid_rules }, 1)?;
            }
            if let Some(enabled) = effects.denylist {
                self.apply_metered_list(uid, false, enabled)?;
            }
            if let Some(enabled) = effects.allowlist {
                self.apply_metered_list(uid, true, enabled)?;
            }
            Ok(())
        })();
        trace_end(TAG_NETWORK);
        result
    }

    fn apply_metered_list(&self, uid: i32, allowlist: bool, enabled: bool)
        -> Result<(), CallbackFailure> {
        let apply = |uid| {
            if allowlist {
                self.network_management.set_uid_on_metered_network_allowlist(uid, enabled)
            } else {
                self.network_management.set_uid_on_metered_network_denylist(uid, enabled)
            }
        };
        let record = |uid| {
            if allowlist { self.logger.metered_allowlist_changed(uid, enabled); }
            else { self.logger.metered_denylist_changed(uid, enabled); }
        };
        for target_uid in [Some(uid), super::is_application_uid(uid).then_some(uid.wrapping_add(10_000))]
            .into_iter().flatten() {
            match apply(target_uid) {
                Ok(()) => record(target_uid),
                Err(error) if error.exception_code() == ExceptionCode::ILLEGAL_STATE => {
                    let list = if allowlist { "allowlist" } else { "denylist" };
                    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                        &format!("problem setting {list} ({enabled}) rules for {uid}"),
                        Some(&error.to_string()));
                    break;
                }
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                    // Original wrapper ignores RemoteException; any first-UID failure skips
                    // the sdkSandboxUid call, but the caller still processes its next list.
                    break;
                }
                Err(error) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error)),
            }
        }
        Ok(())
    }

    fn wait_for_admin_data(&self) -> Result<(), CallbackFailure> {
        let package_manager = self
            .context
            .package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| CallbackFailure::new(original_null("PackageManager")))?;
        if !package_manager
            .has_system_feature(Some("android.software.device_admin"), 0)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
        {
            return Ok(());
        }
        if self.admin_wait_mode == NetworkPolicyAdminWaitMode::CoreRecoveryDevicePolicyDeferred {
            self.admin_wait_was_deferred.store(true, Ordering::Release);
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                "CORE RECOVERY DIAGNOSTIC: DevicePolicy admin task is deferred; skipping only its NPMS wait. Admin policy data has not been confirmed, normal NetworkPolicy readiness is not established.");
            return Ok(());
        }
        match self
            .owner
            .inner
            .admin_data_available_latch
            .await_nanos_interruptibly(10_000_000_000)
        {
            Ok(true) => Ok(()),
            Ok(false) => Err(ready_illegal_state("Wait for admin data timed out.", None)),
            Err(interrupted) => {
                let outcome = native_thread_client::Thread::current().interrupt();
                assert!(
                    outcome.payload.is_null(),
                    "self-interrupt unexpectedly failed"
                );
                drop(interrupted);
                Err(ready_illegal_state(
                    "Wait for admin data interrupted.",
                    None,
                ))
            }
        }
    }

    fn init_service(self: &Arc<Self>, complete: &CountDownLatch,
        alert_observer: &SpIBinder, uid_observer: &SpIBinder)
        -> Result<(), CallbackFailure> {
        trace_begin(TAG_NETWORK, Some("systemReady"));
        // This read precedes Java's try/finally. If it fails, neither priority restoration
        // nor traceEnd runs; the callback failure keeps its original producer.
        let old_priority = get_thread_priority(my_tid())
            .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
        let result: Result<(), CallbackFailure> = (|| {
            set_current_thread_priority(THREAD_PRIORITY_FOREGROUND).map_err(|error| unsafe {
                CallbackFailure::from_uncaught(error.into_uncaught())
            })?;
            // The original false branch logs and returns without countDown. The true branch
            // advances only to its next real LocalServices/Power/restore dependency.
            let bandwidth = self.network_management.is_bandwidth_control_enabled()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            if !bandwidth {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    "bandwidth controls disabled, unable to enforce policy");
                return Ok(());
            }
            // Original LocalServices assignments happen before either service monitor.
            let usage = crate::native_usage_stats_internal_client::UsageStatsInternal::get();
            *super::lock(&self.usage_stats_internal) = usage;
            #[cfg(native_services_image)]
            let app_standby = NativeAppStandbyNetworkPolicyOwner::get();
            #[cfg(not(native_services_image))]
            let app_standby = AppStandbyInternal::get();
            *super::lock(&self.app_standby_internal) = app_standby;
            let activity = ActivityManagerInternal::get();
            *super::lock(&self.activity_manager_internal) = activity;
            {
            let _uid_rules = self.owner.inner.uid_rules_monitor.enter();
            let _network_policies = self.owner.inner.network_policies_monitor.enter();
            self.update_power_save_whitelist_ul()?;
            let power = Arc::new(PowerManagerInternal::get()
                .ok_or_else(|| original_unfinished("PowerManagerInternal LocalService null"))?);
            *super::lock(&self.power_manager_internal) = Some(power.clone());
            power.register_low_power_mode_observer(NETWORK_FIREWALL_SERVICE_TYPE,
                Arc::new(NetworkFirewallListener { core: Arc::downgrade(self) }))?;
            super::lock(&self.owner.inner.state).restrict_power =
                power.get_low_power_state(NETWORK_FIREWALL_SERVICE_TYPE)?.battery_saver_enabled;
            self.install_restricted_mode_observer()?;
            super::lock(&self.owner.inner.state).restricted_networking_mode =
                self.settings.restricted_networking_mode()
                    .map_err(|error| error.into_callback_failure())?;
            super::lock(&self.owner.inner.state).system_ready = true;
            self.wait_for_admin_data()?;
            self.read_policy_al()?;
            {
                let mut state = super::lock(&self.owner.inner.state);
                state.restrict_background_before_bsm = state.loaded_restrict_background;
            }
            let saver_enabled = power.get_low_power_state(DATA_SAVER_SERVICE_TYPE)?.battery_saver_enabled;
            {
                let mut state = super::lock(&self.owner.inner.state);
                state.restrict_background_low_power_mode = saver_enabled;
                if saver_enabled && !state.loaded_restrict_background {
                    state.loaded_restrict_background = true;
                }
            }
            power.register_low_power_mode_observer(DATA_SAVER_SERVICE_TYPE,
                Arc::new(DataSaverListener { core: Arc::downgrade(self) }))?;
            if self.add_default_restrict_background_allowlist_uids_ul()? {
                self.write_policy_al()?;
            }
            let loaded = super::lock(&self.owner.inner.state).loaded_restrict_background;
            self.set_restrict_background_init_ul(loaded)?;
            self.update_rules_for_app_idle_ul()?;
            self.update_rules_for_restrict_power_ul()?;
            self.update_rules_for_restrict_background_ul()?;
            self.update_restricted_mode_allowlist_ul()?;
            self.update_notifications_nl()?;
            }
            self.register_init_observers(uid_observer, alert_observer)?;
            self.register_init_receivers_before_usage()?;
            self.register_usage_callbacks()?;
            self.register_init_receivers_after_usage()?;
            self.register_network_callback()?;
            self.register_app_idle_listener()?;
            self.register_subscriptions_listener()?;
            // This is the source method's final action. Future broadcasts/network callbacks
            // remain diagnostic P1 at their own entry; they are not synchronous init work.
            complete.count_down();
            Ok(())
        })();
        // Java's finally evaluates restoration before traceEnd. A restoration failure
        // supersedes the pending init failure and skips traceEnd.
        set_current_thread_priority(old_priority)
            .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
        trace_end(TAG_NETWORK);
        result
    }

    // Called while both original policy monitors are held. AtomicFile owns recovery, commit
    // logging, and rollback; the shared TypedXmlSerializer chooses the original ABX/text form.
    fn write_policy_al(&self) -> Result<(), CallbackFailure> {
        let mut file = super::lock(&self.policy_file);
        let mut output = match file.start_write(0) {
            Ok(output) => output,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => return Ok(()),
            Err(error) => return Err(CallbackFailure::new(error)),
        };
        let write: Result<(), Box<dyn Error + Send + Sync>> = (|| {
            let mut out = ResolvedSerializer::new(&mut output)?;
            out.start_document()?;
            out.start_tag("policy-list")?;
            out.attribute_int("version", 14)?;
            let state = super::lock(&self.owner.inner.state);
            out.attribute_boolean("restrictBackground", state.restrict_background)?;
            for (template, policy) in &state.network_policies {
                if !template.is_persistable() { continue; }
                let identity = template.policy_persistence_fields();
                let cycle = policy.cycle_persistence_fields();
                let fields = policy.fields();
                out.start_tag("network-policy")?;
                out.attribute_int("networkTemplate", identity.match_rule)?;
                if let Some(subscriber_id) = identity.subscriber_id.as_deref() {
                    out.attribute("subscriberId", subscriber_id)?;
                }
                out.attribute_int("subscriberIdMatchRule",
                    if identity.subscriber_id.is_some() { 0 } else { 1 })?;
                if let Some(network_id) = identity.network_id.as_deref() {
                    out.attribute("networkId", network_id)?;
                }
                out.attribute_int("templateMetered", identity.meteredness)?;
                for (name, value) in [
                    ("cycleStart", cycle.start.as_deref()),
                    ("cycleEnd", cycle.end.as_deref()),
                    ("cyclePeriod", cycle.period.as_deref()),
                ] {
                    if let Some(value) = value { out.attribute(name, value)?; }
                }
                out.attribute_long("warningBytes", fields.warning_bytes)?;
                out.attribute_long("limitBytes", fields.limit_bytes)?;
                out.attribute_long("lastWarningSnooze", fields.last_warning_snooze)?;
                out.attribute_long("lastLimitSnooze", fields.last_limit_snooze)?;
                out.attribute_boolean("metered", fields.metered)?;
                out.attribute_boolean("inferred", fields.inferred)?;
                out.end_tag("network-policy")?;
            }
            for (&uid, &policy) in &state.uid_policies {
                if policy == 0 { continue; }
                out.start_tag("uid-policy")?;
                out.attribute_int("uid", uid)?;
                out.attribute_int("policy", policy)?;
                out.end_tag("uid-policy")?;
            }
            out.end_tag("policy-list")?;
            out.start_tag("whitelist")?;
            for &uid in &state.revoked_restrict_background_allowlist_uids {
                out.start_tag("revoked-restrict-background")?;
                out.attribute_int("uid", uid)?;
                out.end_tag("revoked-restrict-background")?;
            }
            out.end_tag("whitelist")?;
            out.end_document()?;
            Ok(())
        })();
        match write {
            Ok(()) => match file.finish_write(Some(&output)) {
                Ok(()) => Ok(()),
                Err(error) if native_framework::native_atomic_file::is_io_error(&error) =>
                    file.fail_write(Some(&output)).map_err(CallbackFailure::new),
                Err(error) => Err(CallbackFailure::new(error)),
            },
            Err(error) if native_framework::native_xml::serializer::is_io_error(error.as_ref()) =>
                file.fail_write(Some(&output)).map_err(CallbackFailure::new),
            Err(error) => Err(CallbackFailure::from_boxed(error)),
        }
    }

    // Called with the original UID-rules then network-policies monitor order by initService.
    // Each record is applied before the parser advances again, preserving readPolicyAL's
    // partial state when a later ABX/typed-attribute failure is caught by its owner.
    fn read_policy_al(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let _uid_rules = self.owner.inner.uid_rules_monitor.enter();
        let _network_policies = self.owner.inner.network_policies_monitor.enter();
        {
            let mut state = super::lock(&self.owner.inner.state);
            state.network_policies.clear();
            state.uid_policies.clear();
        }
        let opened = {
            let file = super::lock(&self.policy_file);
            PolicyReader::open(&file)
        };
        let mut reader = match opened {
            Ok(reader) => reader,
            Err(crate::native_network_policy_device_idle::policy_restore::RestoreError::Io(error))
                if native_framework::native_atomic_file::is_file_not_found(&error) =>
            {
                let restrict = self.settings.default_restrict_background()
                    .map_err(|error| error.into_callback_failure())?;
                super::lock(&self.owner.inner.state).loaded_restrict_background = restrict;
                return Ok(());
            }
            Err(error) => return Err(native_framework::native_handler_runtime::CallbackFailure::new(error)),
        };
        while let Some(record) = reader
            .next_record()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
        {
            match record {
                Record::RootRestrictBackground(value) => {
                    super::lock(&self.owner.inner.state).loaded_restrict_background = value;
                }
                Record::NetworkPolicy(template, policy) => {
                    if template.is_persistable() {
                        let mut state = super::lock(&self.owner.inner.state);
                        if let Some((_, old)) = state
                            .network_policies
                            .iter_mut()
                            .find(|(existing, _)| existing.eq(&template))
                        {
                            *old = policy;
                        } else {
                            state.network_policies.push((template, policy));
                        }
                    }
                }
                Record::UidPolicy(uid, policy) => {
                    if super::is_application_uid(uid) {
                        self.apply_restored_uid_policy(uid, policy)?;
                    } else {
                        log::warn!("unable to apply policy to UID {uid}; ignoring");
                    }
                }
                Record::RevokedAllowlist(uid) => {
                    super::lock(&self.owner.inner.state)
                        .revoked_restrict_background_allowlist_uids
                        .insert(uid);
                }
                Record::DeprecatedAllowlist(uid) => {
                    let policy = super::lock(&self.owner.inner.state)
                        .uid_policies
                        .get(&uid)
                        .copied()
                        .unwrap_or(0);
                    if policy & 1 != 0 {
                        log::warn!("ignoring restrict-background-allowlist for {uid} because its policy is {policy}");
                    } else if super::is_application_uid(uid) {
                        self.apply_restored_uid_policy(uid, policy | 4)?;
                    } else {
                        log::warn!("unable to update policy on UID {uid}");
                    }
                }
            }
        }
        Ok(())
    }

    fn enforce_any(&self, permissions: &[&str]) -> binder::Result<()> {
        for permission in permissions {
            if self.context.check_calling_or_self_permission(permission)? == 0 {
                return Ok(());
            }
        }
        Err(Status::new_exception_str(
            ExceptionCode::SECURITY,
            Some(&format!(
                "Requires one of the following permissions: {}.",
                permissions.join(", ")
            )),
        ))
    }

    fn listener(&self, token: Option<SpIBinder>, add: bool) -> binder::Result<()> {
        // Objects.requireNonNull(listener) precedes the permission checks.
        let token = token
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER, None::<&str>))?;
        self.enforce_any(&[CONNECTIVITY_INTERNAL, OBSERVE_NETWORK_POLICY])?;
        if add {
            self.owner.register_listener(token)
        } else {
            self.owner.unregister_listener(&token)
        }
    }

    fn int_query(&self, operation: i32, uid: i32, _metered: bool) -> binder::Result<i32> {
        match operation {
            14 => {
                self.enforce_any(&[NETWORK_STACK, MAINLINE_NETWORK_STACK])?;
                let _uid_rules = self.owner.inner.uid_rules_monitor.enter();
                let state = super::lock(&self.owner.inner.state);
                // getRestrictBackgroundStatusInternal clears identity only while calling
                // getUidPolicy under the original mUidRulesFirstLock.
                let policy = {
                    let _identity = BinderCallingIdentity::clear();
                    state.uid_policies.get(&uid).copied().unwrap_or(0)
                };
                if policy == 1 {
                    Ok(3)
                } else if !state.restrict_background {
                    Ok(1)
                } else if policy & 4 != 0 {
                    Ok(2)
                } else {
                    Ok(3)
                }
            }
            25 | 26 => {
                self.context
                    .enforce_calling_or_self_permission(OBSERVE_NETWORK_POLICY, Some(TAG))?;
                // The query also writes NetworkPolicyLogger/StatLogger metrics and acquires
                // mUidBlockedState's separate monitor. The existing DeviceIdle slice only has
                // part of that state; a boolean here would falsely claim a complete query.
                Err(Status::new_exception_str(
                    ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("NetworkPolicy UID blocked-state query/logging is unfinished"),
                ))
            }
            _ => Err(StatusCode::UNKNOWN_TRANSACTION.into()),
        }
    }

    fn set_app_idle_whitelist(
        &self,
        uid: i32,
        enabled: bool,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.context
            .enforce_calling_or_self_permission(MANAGE_NETWORK_POLICY, Some(TAG))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let _uid_rules = self.owner.inner.uid_rules_monitor.enter();
        let state = super::lock(&self.owner.inner.state);
        if state.app_idle_temp_allowlist_uids.contains(&uid) == enabled {
            return Ok(());
        }
        drop(state);
        Err(original_unfinished(
            "setAppIdleWhitelist logger/rule mutation",
        ))
    }
}

enum PolicyCall {
    Listener(Option<SpIBinder>, bool),
    Query(i32, i32, bool),
}

fn policy_endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        6 => (
            "registerListener",
            "AIDL::java::INetworkPolicyManager::registerListener::server",
        ),
        7 => (
            "unregisterListener",
            "AIDL::java::INetworkPolicyManager::unregisterListener::server",
        ),
        14 => (
            "getRestrictBackgroundStatus",
            "AIDL::java::INetworkPolicyManager::getRestrictBackgroundStatus::server",
        ),
        25 => (
            "isUidNetworkingBlocked",
            "AIDL::java::INetworkPolicyManager::isUidNetworkingBlocked::server",
        ),
        26 => (
            "isUidRestrictedOnMeteredNetworks",
            "AIDL::java::INetworkPolicyManager::isUidRestrictedOnMeteredNetworks::server",
        ),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.net.NetworkPolicyManagerService",
        method_name,
        transaction_code: code as i32,
        trace_name: Some(trace_name),
    })
}

extern "C" fn before_policy_header(
    code: u32,
    _: *const c_void,
    _: *mut c_void,
    flags: u32,
    _: *mut c_void,
) -> *mut c_void {
    policy_endpoint(code).map_or(std::ptr::null_mut(), |endpoint| {
        native_framework::native_framework_binder_dispatch_client::preopen(endpoint, flags)
    })
}

fn decode_policy_call(code: u32, data: &BorrowedParcel<'_>) -> Result<PolicyCall, StatusCode> {
    let call = match code {
        6 | 7 => PolicyCall::Listener(data.read::<Option<SpIBinder>>()?, code == 6),
        14 | 25 | 26 => {
            let uid = data.read::<i32>()?;
            let metered = if code == 25 {
                data.read::<bool>()?
            } else {
                false
            };
            PolicyCall::Query(code as i32, uid, metered)
        }
        _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
    };
    if data.get_data_position() != data.get_data_size() {
        return Err(StatusCode::BAD_VALUE);
    }
    Ok(call)
}

struct PolicyBinder(Arc<Core>);
impl Interface for PolicyBinder {}
impl Remotable for PolicyBinder {
    fn get_descriptor() -> &'static str {
        SERVICE_DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(
                class,
                before_policy_header,
            );
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("INetworkPolicyManager class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        match policy_endpoint(code) {
            Some(endpoint) => {
                let mut dispatch = Transaction::enter(endpoint)?;
                let result = match decode_policy_call(code, data) {
                    Err(error) => dispatch.recover_parcel_decode_failure(error, reply),
                    Ok(PolicyCall::Listener(token, add)) => match self.0.listener(token, add) {
                        Ok(()) => reply.write(&Status::ok()),
                        Err(error) => dispatch.recover_service_failure(&error, reply),
                    },
                    Ok(PolicyCall::Query(operation, uid, metered)) => {
                        match self.0.int_query(operation, uid, metered) {
                            Ok(value) => reply
                                .write(&Status::ok())
                                .and_then(|()| reply.write(&value)),
                            Err(error) => dispatch.recover_service_failure(&error, reply),
                        }
                    }
                };
                dispatch.finish(data, reply);
                result
            }
            // Known original AIDL methods are not UNKNOWN_TRANSACTION: a proxy must not
            // interpret an empty/default reply as successful policy mutation or query.
            None if (1..=26).contains(&code) => reply.write(&Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION,
                Some("NetworkPolicyManagerService transaction outside paired path"),
            )),
            None => Err(StatusCode::UNKNOWN_TRANSACTION),
        }
    }
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

unsafe fn borrowed_binder(pointer: *mut c_void) -> Option<SpIBinder> {
    extern "C" {
        fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder);
    }
    let pointer = pointer.cast::<binder::unstable_api::AIBinder>();
    if pointer.is_null() {
        return None;
    }
    AIBinder_incStrong(pointer);
    binder::unstable_api::new_spibinder(pointer)
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Core>>()));
}
unsafe extern "C" fn local_listener(
    context: *mut c_void,
    token: *mut c_void,
    add: bool,
    complete: native_framework::native_network_policy_manager_client::ManagerResult,
    output: *mut c_void,
) {
    let result = (*context.cast::<Arc<Core>>()).listener(borrowed_binder(token), add);
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_int_query(
    context: *mut c_void,
    operation: i32,
    uid: i32,
    metered: bool,
    complete: native_framework::native_network_policy_manager_client::ManagerIntResult,
    output: *mut c_void,
) {
    match (*context.cast::<Arc<Core>>()).int_query(operation, uid, metered) {
        Ok(value) => complete(output, value, StatusRef::OK),
        Err(error) => complete(output, 0, StatusRef::borrow(&error)),
    }
}
static LOCAL: NetworkPolicyServiceLocal = NetworkPolicyServiceLocal {
    listener: local_listener,
    int_query: local_int_query,
};

unsafe extern "C" fn local_admin_data_available(context: *mut c_void) {
    (&*context.cast::<Arc<Core>>())
        .owner
        .on_admin_data_available();
}

unsafe extern "C" fn local_set_metered_restricted_packages_async(
    context: *mut c_void,
    package_names: *const PolicyPackageName,
    package_count: usize,
    user_id: i32,
) -> *mut c_void {
    let mut names = BTreeSet::new();
    for package in std::slice::from_raw_parts(package_names, package_count) {
        let bytes = std::slice::from_raw_parts(package.data, package.len);
        match String::from_utf8(bytes.to_vec()) {
            Ok(name) => { names.insert(name); }
            Err(error) => return CallbackFailure::new(error).into_owned_handle(),
        }
    }
    (&*context.cast::<Arc<Core>>()).owner
        .set_metered_restricted_packages_async(names, user_id)
        .err().map_or(std::ptr::null_mut(), |error| {
            CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)).into_owned_handle()
        })
}

unsafe extern "C" fn local_set_app_idle(
    context: *mut c_void,
    uid: i32,
    enabled: bool,
) -> *mut c_void {
    (*context.cast::<Arc<Core>>())
        .set_app_idle_whitelist(uid, enabled)
        .err()
        .map_or(
            std::ptr::null_mut(),
            native_framework::native_handler_runtime::CallbackFailure::into_owned_handle,
        )
}
unsafe extern "C" fn local_get_quota(
    _context: *mut c_void,
    _net_id: i32,
    _quota_type: i32,
    _output: *mut i64,
) -> *mut c_void {
    original_unfinished("subscription quota network/subId lookup").into_owned_handle()
}
static INTERNAL: NetworkPolicyManagerInternalTable = NetworkPolicyManagerInternalTable {
    on_admin_data_available: local_admin_data_available,
    set_metered_restricted_packages_async: local_set_metered_restricted_packages_async,
    set_app_idle_whitelist: local_set_app_idle,
    get_subscription_opportunistic_quota: local_get_quota,
};

/// Same service object used by the original Binder and LocalServices publications.
pub struct NetworkPolicyProduction {
    core: Arc<Core>,
    binder: SpIBinder,
    // This lives beside, not inside, Core. NMS's RemoteCallbackList retains the same Binder;
    // its local attachment owns Core without creating an uncollectable Core→Binder→Core cycle.
    alert_observer: BaseNetworkObserver,
    // AMS retains this same Binder, which owns Core. Keeping it beside Core avoids a
    // Core→observer→Core cycle while preserving original callback lifetime.
    uid_observer: RawUidObserver,
}
impl NetworkPolicyProduction {
    /// Original constructor order, ending in LocalServices publication. The caller publishes
    /// `as_binder()` as `netpolicy` only after this returns, before constructing Connectivity.
    // Preserve the original constructor's ordered dependencies; the diagnostic
    // admin-wait mode is an explicit additional input, not a new shared owner.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        activity_manager: SpIBinder,
        network_management: Option<SpIBinder>,
        dependencies: NativeNetworkPolicyDeviceIdleDependencies,
        configuration: NativeNetworkPolicyDeviceIdleConfiguration,
        settings: NativeNetworkPolicySettingsClient,
        admin_wait_mode: NetworkPolicyAdminWaitMode,
    ) -> Result<Self, NetworkPolicyStartError> {
        // Java initializes mAdminDataAvailableLatch before mLogger and before evaluating the
        // forwarding constructor's PM / Clock / Environment / Dependencies arguments.
        let admin_data_available_latch = CountDownLatch::one();
        let logger = Arc::new(
            PolicyLogger::new().map_err(|error| io::Error::new(io::ErrorKind::Other, error))?);
        // The four-argument overload evaluates AppGlobals PM, BestClock wrapper and
        // Environment before Dependencies(context). The first real clock read occurs during
        // initService updateNotificationsNL, even with no persisted network policies.
        let package_manager = native_framework::native_package_client::NativePackageClient::process_package_manager();
        let clock = BestClock::network_then_system_utc();
        let system_dir = native_framework::AndroidUserStorageEnvironment::
            from_process_environment().map_err(|error| io::Error::new(io::ErrorKind::Other, error))?
            .data_system_directory();
        let deps_network_stats = context
            .network_stats_manager()?
            .ok_or_else(|| original_null("NetworkStatsManager in Dependencies"))?;
        deps_network_stats.set_poll_on_open(false);

        // The forwarding constructor evaluates Dependencies(context) before entering the
        // eight-argument body. That body assigns context/activityManager first, then throws
        // Objects.requireNonNull(networkManagement, "missing networkManagement") here.
        let network_management = network_management.ok_or_else(|| {
            Box::new(Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("missing networkManagement"))) as NetworkPolicyStartError
        })?;

        let power_whitelist_manager = context.power_whitelist_manager()?;
        let user_manager = context.user_manager()?;
        let carrier_config_manager = context.carrier_config_manager()?;
        let network_management: Strong<dyn NetworkManagementPolicy> =
            FromIBinder::try_from(network_management).map_err(|error|
                Box::new(Status::from(error)) as NetworkPolicyStartError)?;
        let owner = NativeNetworkPolicyDeviceIdleOwner::start_with_admin_latch(
            dependencies, configuration, admin_data_available_latch,
            Arc::new(NetworkManagementFirewall { service: network_management.clone(),
                logger: Arc::clone(&logger) }))
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let uid_thread =
            ServiceThread::start("NetworkPolicy.uid", THREAD_PRIORITY_FOREGROUND, false)?;
        let uid_handler = uid_thread.create_handler(false);
        let uid_events = uid_handler.typed(Arc::new(UidDispatcher));
        let policy_path = system_dir.join("netpolicy.xml");
        let file = FilePath::from_native_path(&policy_path)?;
        let policy_file = AtomicFile::with_commit_tag(file, "net-policy".to_owned())?;
        let appops = context.appops_manager()?;
        let network_stats = context
            .network_stats_manager()?
            .ok_or_else(|| original_null("NetworkStatsManager"))?;
        let multipath =
            MultipathPolicyTracker::new(context.clone(), owner.inner.base_handler.clone(),
                Arc::clone(&activity_thread))
                .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let init_handler = owner.inner.base_handler.typed(Arc::new(InitDispatcher));
        let limit_handler = owner.inner.base_handler.typed(Arc::new(LimitDispatcher));
        let persist_handler = owner.inner.base_handler.typed(Arc::new(PersistThresholdDispatcher));
        let core = Arc::new(Core {
            context,
            activity_thread,
            owner,
            logger,
            _activity_manager: activity_manager,
            network_management,
            _package_manager: package_manager,
            clock,
            power_whitelist_manager,
            admin_wait_mode,
            admin_wait_was_deferred: AtomicBool::new(false),
            settings,
            power_manager_internal: Mutex::new(None),
            restricted_observer: Mutex::new(None),
            restricted_registration: Mutex::new(None),
            receiver_registrations: Mutex::new(Vec::new()),
            network_callback: Mutex::new(None),
            app_idle_listener: Mutex::new(None),
            subscriptions_listener: Mutex::new(None),
            usage_stats_internal: Mutex::new(None),
            app_standby_internal: Mutex::new(None),
            activity_manager_internal: Mutex::new(None),
            user_manager,
            _carrier_config_manager: carrier_config_manager,
            _uid_thread: uid_thread,
            _uid_handler: uid_handler,
            uid_events,
            uid_callback_infos: Mutex::new(std::collections::BTreeMap::new()),
            policy_file: Mutex::new(policy_file),
            _appops: appops,
            _deps_network_stats: deps_network_stats,
            _network_stats: network_stats,
            stats_callback: Mutex::new(None),
            stats_callback_received: AtomicBool::new(false),
            multipath,
            connectivity_manager: Mutex::new(None),
            metered_ifaces: Mutex::new(BTreeSet::new()),
            init_handler,
            limit_handler,
            persist_handler,
        });
        let alert_observer = unsafe { BaseNetworkObserver::new(
            Box::into_raw(Box::new(core.clone())).cast(),
            &ALERT_OBSERVER_LOCAL,
            release_alert_core,
        ) }.map_err(|error| Box::new(Status::from(error)) as NetworkPolicyStartError)?;
        let uid_observer = RawUidObserver::new(Arc::new(PolicyUidObserver(core.clone())));
        let binder = Binder::new(PolicyBinder(core.clone())).as_binder();
        assert!(
            unsafe {
                native_framework::native_framework_binder_client::attach_interface(
                    &binder,
                    SERVICE_DESCRIPTOR,
                    Box::into_raw(Box::new(core.clone())).cast(),
                    (&LOCAL as *const NetworkPolicyServiceLocal).cast(),
                    release_local,
                )
            },
            "NPMS Binder local interface attachment"
        );
        unsafe {
            native_network_policy_manager_internal::publish(
                Box::into_raw(Box::new(core.clone())).cast(),
                &INTERNAL,
                release_local,
            )?;
        }
        Ok(Self { core, binder, alert_observer, uid_observer })
    }

    /// The original Binder identity for ServiceManager.addService("netpolicy").
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone()
    }

    /// Indicates that this diagnostic run passed the admin wait without admin completion.
    /// `system_ready` can still finish its other actions; that is not normal policy readiness.
    pub fn was_admin_wait_deferred(&self) -> bool {
        self.core.admin_wait_was_deferred.load(Ordering::Acquire)
    }

    /// The original DeviceIdle bridge retains this same NPMS owner after publication.
    pub fn device_idle_owner(&self) -> Arc<NativeNetworkPolicyDeviceIdleOwner> {
        self.core.owner.clone()
    }

    /// Original LocalService callback on this same published NPMS, not its legacy slice.
    pub fn on_temp_power_save_allowlist_change(&self, app_id: i32, added: bool,
        reason_code: i32, reason: Option<&str>) -> Result<(), CallbackFailure> {
        let _uid_rules = self.core.owner.inner.uid_rules_monitor.enter();
        if !super::lock(&self.core.owner.inner.state).system_ready { return Ok(()); }
        self.core.logger.temp_power_save_allowlist_changed(app_id, added, reason_code, reason);
        {
            let mut state = super::lock(&self.core.owner.inner.state);
            if added { state.temporary_app_ids.insert(app_id); }
            else { state.temporary_app_ids.remove(&app_id); }
        }
        let users = self.core.user_manager.as_ref().ok_or_else(null_callback_failure)?
            .users().map_err(
                native_framework::native_binder_death::failure::status_to_callback_failure)?;
        for user in users {
            let uid = native_framework::native_user_handle::get_uid(user.id, app_id);
            self.core.update_rule_for_app_idle_ul(uid, -1)?;
            self.core.update_rule_for_power_save_uid_ul(uid, super::FIREWALL_CHAIN_DOZABLE)?;
            self.core.update_rule_for_power_save_uid_ul(uid, super::FIREWALL_CHAIN_POWERSAVE)?;
            self.core.update_rules_for_power_restrictions_ul(uid)?;
        }
        Ok(())
    }

    /// Original `INetworkPolicyManager.setDeviceIdleMode` entry used by DeviceIdle. This
    /// remains on the same NPMS Core, with its original permission and UID-rules monitor.
    pub fn set_device_idle_mode(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.core.context
            .enforce_calling_or_self_permission(MANAGE_NETWORK_POLICY, Some(TAG))
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        trace_begin(TAG_NETWORK, Some("setDeviceIdleMode"));
        let result = (|| {
            let _uid_rules = self.core.owner.inner.uid_rules_monitor.enter();
            let mut state = super::lock(&self.core.owner.inner.state);
            if state.device_idle_mode == enabled { return Ok(false); }
            state.device_idle_mode = enabled;
            self.core.logger.device_idle_mode_enabled(enabled);
            if state.system_ready {
                return Err(original_unfinished("setDeviceIdleMode handleDeviceIdleModeChangedUL"));
            }
            Ok(true)
        })();
        if matches!(&result, Ok(true)) {
            let tag = if enabled { 34004 } else { 34007 };
            let _ = native_framework::native_event_log_client::write_event_array(tag,
                Some(&[native_framework::native_event_log_client::EventItem::String("net")]));
        }
        trace_end(TAG_NETWORK);
        result.map(|_| ())
    }

    /// Original SystemServer call after ConnectivityService construction/publication.
    pub fn bind_connectivity_manager(&self) -> Result<(), NetworkPolicyStartError> {
        let manager = self
            .core
            .context
            .connectivity_manager()?
            .ok_or_else(|| original_null("ConnectivityManager"))?;
        *self
            .core
            .connectivity_manager
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(manager);
        Ok(())
    }

    /// Original phase-550 call: set the manager-ready field, post on the existing
    /// NetworkPolicy Handler, and return the same latch. Handler.post(false) is ignored by
    /// Java; it must not become an extra readiness error or a synthetic countDown.
    pub fn network_score_and_network_management_service_ready(
        &self,
    ) -> Result<Arc<CountDownLatch>, CallbackFailure> {
        super::lock(&self.core.owner.inner.state).network_manager_ready = true;
        let complete = Arc::new(CountDownLatch::one());
        let event = InitEvent {
            core: self.core.clone(),
            complete: complete.clone(),
            alert_observer: self.alert_observer.as_binder(),
            uid_observer: self.uid_observer.as_binder(),
        };
        match self
            .core
            .init_handler
            .send(event, MessageOptions::default())
        {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(complete),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Original `systemReady`: one timed AQS wait on the returned latch. An interrupt has
    /// priority over timeout, and its catch restores this same Thread's flag before throwing.
    /// Multipath starts only after a successful countDown, never on timeout or interruption.
    pub fn system_ready(&self, complete: &CountDownLatch) -> Result<(), CallbackFailure> {
        match complete.await_nanos_interruptibly(30_000_000_000) {
            Ok(true) => {
                self.core.multipath.start()
            }
            Ok(false) => Err(ready_illegal_state(
                "Service NetworkPolicy init timeout",
                None,
            )),
            Err(interrupted) => {
                let outcome = native_thread_client::Thread::current().interrupt();
                // Thread.currentThread().interrupt() is the self-interrupt path: the
                // shared Thread owner cannot invoke a Blocker callback on this target.
                assert!(
                    outcome.payload.is_null(),
                    "self-interrupt unexpectedly failed"
                );
                Err(ready_illegal_state(
                    "Service NetworkPolicy init interrupted",
                    Some(interrupted.into_uncaught()),
                ))
            }
        }
    }
}
