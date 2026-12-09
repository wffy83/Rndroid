// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's remaining API-34 constructor slots. Its Binder is created only after
//! this sequence returns; original registrations already accepted are not rolled back on error.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::automatic_on_off_keepalive_tracker::AutomaticOnOffKeepaliveTracker;
use crate::binder_service::ConnectivityServiceBinder;
use crate::companion_device_proxy::CompanionDeviceManagerProxyService;
use crate::constructor_feature::should_register_uid_frozen_callback;
use crate::constructor_post_policy::ConstructorPostPolicyStage;
use crate::dns_manager::DnsManager;
use crate::dscp::DscpPolicyTracker;
use crate::ingress_rate_limit;
use crate::linger_monitor::LingerMonitor;
use crate::multinetwork_policy_tracker::MultinetworkPolicyTracker;
use crate::netd_callback::NetdCallback;
use crate::network_activity_tracker::{
    data_activity_broadcast_for_context, LegacyNetworkActivityTracker,
};
use crate::network_agent_info::NoServiceNetworkAgentInfo;
use crate::network_notification_manager::NetworkNotificationManager;
use crate::network_ranker::{Configuration as RankerConfiguration, NetworkRanker};
use crate::qos_callback_tracker::QosCallbackTracker;
use crate::request_dispatch::{LiveNetworkCollections, RequestEvents};
use crate::settings_observer::SettingsObserver;
use native_settings_int_sdk::NativeSettingsIntClient;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::CallbackFailure;
use std::error::Error;
use std::io;
use std::sync::Arc;
use std::sync::Mutex;

use crate::network_activity_tracker::NetworkActivityError;

const TAG: &str = "ConnectivityService";
const DAILY_LIMIT: &str = "network_switch_notification_daily_limit";
const RATE_LIMIT_MILLIS: &str = "network_switch_notification_rate_limit_millis";

/// Each `?` retains its original owner error; a later registration never rewinds earlier ones.
pub type ConstructorTailError = Box<dyn Error + Send + Sync>;

/// Transfers only the actual constructor's already-erased failures. Each known carrier
/// returns its original producer reference; unknown typed diagnostics remain explicitly opaque.
pub(crate) fn constructor_tail_failure(error: ConstructorTailError) -> CallbackFailure {
    if error.is::<CallbackFailure>() { return *error.downcast::<CallbackFailure>().unwrap(); }
    if error.is::<native_context_sdk::Error>() {
        return error.downcast::<native_context_sdk::Error>().unwrap().into_callback_failure();
    }
    if error.is::<binder::Status>() {
        return native_binder_failure_sdk::status_to_callback_failure(
            *error.downcast::<binder::Status>().unwrap());
    }
    if error.is::<io::Error>() {
        return native_handler_runtime::callback_failure_from_io(*error.downcast::<io::Error>().unwrap());
    }
    if error.is::<crate::network_agent_info::NoServiceAgentError>() {
        return error.downcast::<crate::network_agent_info::NoServiceAgentError>().unwrap()
            .into_callback_failure();
    }
    if error.is::<crate::settings_observer::SettingsObserverError>() {
        use crate::settings_observer::SettingsObserverError;
        return match *error.downcast::<SettingsObserverError>().unwrap() {
            SettingsObserverError::Context(error) | SettingsObserverError::Content(error) =>
                error.into_callback_failure(),
        };
    }
    if error.is::<crate::automatic_on_off_keepalive_tracker::AutomaticKeepaliveError>() {
        use crate::automatic_on_off_keepalive_tracker::AutomaticKeepaliveError;
        return match *error.downcast::<AutomaticKeepaliveError>().unwrap() {
            AutomaticKeepaliveError::Netd(error) => error,
            AutomaticKeepaliveError::AlarmManager(error) | AutomaticKeepaliveError::AlarmSet(error) =>
                error.into_callback_failure(),
            AutomaticKeepaliveError::Keepalive(error) => keepalive_resource_failure(error),
            AutomaticKeepaliveError::Stats(error) => keepalive_stats_failure(error),
        };
    }
    if error.is::<crate::multinetwork_policy_tracker::MultinetworkPolicyError>() {
        use crate::multinetwork_policy_tracker::MultinetworkPolicyError;
        return match *error.downcast::<MultinetworkPolicyError>().unwrap() {
            MultinetworkPolicyError::Resolver(error) | MultinetworkPolicyError::Context(error)
                | MultinetworkPolicyError::Content(error) | MultinetworkPolicyError::Telephony(error)
                | MultinetworkPolicyError::Receiver(error) => error.into_callback_failure(),
            MultinetworkPolicyError::Settings(error) | MultinetworkPolicyError::Callback(error) => error,
            MultinetworkPolicyError::DeviceConfig(error) =>
                native_binder_failure_sdk::status_to_callback_failure(error),
            MultinetworkPolicyError::ResourcePackage(error) => error.into_callback_failure(),
            MultinetworkPolicyError::ResourceRead(error)
                | MultinetworkPolicyError::SubscriptionResources(error) =>
                    crate::connectivity_resources::resource_read_failure(error),
        };
    }
    if error.is::<native_net_device_config_utils_client::Error>() {
        return match *error.downcast::<native_net_device_config_utils_client::Error>().unwrap() {
            native_net_device_config_utils_client::Error::Framework(error) => error.into_callback_failure(),
            other => CallbackFailure::new(other),
        };
    }
    CallbackFailure::from_boxed(error)
}

fn keepalive_resource_failure(error: crate::keepalive_resources::KeepaliveResourceError)
    -> CallbackFailure {
    match error {
        crate::keepalive_resources::KeepaliveResourceError::Resource(error) => error.into_callback_failure(),
        other => CallbackFailure::new(other),
    }
}
fn keepalive_stats_failure(error: crate::keepalive_stats_tracker::KeepaliveStatsError)
    -> CallbackFailure {
    use crate::keepalive_stats_tracker::KeepaliveStatsError;
    match error {
        KeepaliveStatsError::Subscription(error) | KeepaliveStatsError::Receiver(error) =>
            error.into_callback_failure(),
        KeepaliveStatsError::BackgroundThread(error) => error,
        KeepaliveStatsError::Post(native_handler_runtime::HandlerError::CallbackFailed(error)) => error,
        other => CallbackFailure::new(other),
    }
}

fn unfinished_callback(event: i32) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("ConnectivityService Settings Handler event {event} is unfinished"),
    ))
}

fn rate_limit(settings: &NativeSettingsIntClient) -> Result<i64, CallbackFailure> {
    // Settings.Global.getLong falls back on a missing/malformed decimal; the same shared
    // parser is used by the Settings owner and no second provider/cache is constructed.
    let value = settings.global_string(RATE_LIMIT_MILLIS)?;
    Ok(value
        .as_deref()
        .and_then(|text| {
            native_decimal_parse::i64_from_utf16(&text.to_utf16_vec())
        })
        .unwrap_or(60_000))
}

/// Retains every constructor object and the one IConnectivityManager Binder. The Initializer
/// still publishes that Binder at its original onStart slot after successful construction.
#[allow(dead_code)] // Consumer publication is owned by SystemServer/Connectivity Initializer.
pub struct ConnectivityServiceProduction {
    pub(crate) previous: ConstructorPostPolicyStage,
    pub(crate) settings: NativeSettingsIntClient,
    pub(crate) device_config: SystemServerDeviceConfig,
    pub(crate) system_ready: Mutex<bool>,
    pub(crate) dns_callback: Mutex<Option<Arc<crate::dns_resolver_callback::DnsResolverCallback>>>,
    network_activity: Arc<LegacyNetworkActivityTracker>,
    settings_observer: SettingsObserver,
    keepalive: AutomaticOnOffKeepaliveTracker,
    notifier: Arc<NetworkNotificationManager>,
    qos: Arc<QosCallbackTracker>,
    linger: LingerMonitor,
    multipath: MultinetworkPolicyTracker,
    ranker: NetworkRanker,
    dns: DnsManager,
    no_service_network: NoServiceNetworkAgentInfo,
    // Published CS is shared by its SystemService lifecycle and Binder clients. Policy
    // operations still enter on the CS Handler; this lock is the Rust ownership boundary
    // for that one tracker, not a second DSCP registry or permission for parallel access.
    dscp: Mutex<Option<DscpPolicyTracker>>,
    ingress_rate_limit: i64,
    companion_proxy: CompanionDeviceManagerProxyService,
    pub(crate) request_events: Arc<RequestEvents>,
    binder: ConnectivityServiceBinder,
}

impl ConnectivityServiceProduction {
    /// Continues the exact constructor order from `mNetworkActivityTracker` through the final
    /// feature decision. A positive frozen-socket feature keeps an explicit gate until the
    /// original ActivityManager direct-executor callback is paired; no Binder is published.
    pub fn complete(
        previous: ConstructorPostPolicyStage,
        settings: NativeSettingsIntClient,
        device_config: &SystemServerDeviceConfig,
    ) -> Result<Arc<Self>, ConstructorTailError> {
        let context = previous.previous.prefix.context.clone();
        let handler = previous.previous.prefix.handler.clone();
        let netd = previous.previous.prefix.netd.clone();
        let networks: Arc<LiveNetworkCollections> = previous.previous.networks.clone();
        let network_activity = Arc::new(LegacyNetworkActivityTracker::new(
            context.clone(),
            handler.clone(),
            netd.clone(),
            data_activity_broadcast_for_context(context.clone()),
        ));

        let activity = network_activity.clone();
        let link_networks = networks.clone();
        let removed_networks = networks.clone();
        let netd_callback = NetdCallback::new(
            Arc::new(move |active, transport, timestamp_ns, _uid| {
                activity
                    .set_and_report_network_active(active, transport, timestamp_ns)
                    .map_err(NetworkActivityError::into_callback_failure)
            }),
            Arc::new(move |interface, up| {
                link_networks
                    .on_interface_link_state_changed(interface, up)
                    .map_err(CallbackFailure::new)
            }),
            Arc::new(move |interface| {
                removed_networks
                    .on_interface_removed(interface)
                    .map_err(CallbackFailure::new)
            }),
        );
        // The original constructor catches only RemoteException/ServiceSpecificException here.
        let netd = netd.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "INetd was null at listener registration",
            )
        })?;
        if let Err(error) = netd_callback.register(&netd) {
            if error.is_constructor_caught() {
                native_log_output::error(
                    native_log_output::MAIN,
                    TAG,
                    &format!("Error registering event listener :{error}"),
                );
            } else {
                return Err(Box::new(error));
            }
        }
        // The original NetdCallback is a constructor-local object; after successful register,
        // only netd's Binder registration retains it. CS does not add an extra field reference.
        drop(netd_callback);

        // ContentObserver retains this callback on the original CS Handler. The five Settings
        // events are not acknowledged as no-ops: any actual delivery is an explicit gate until
        // the corresponding Proxy/always-on/preferred-UID/ingress consumer is paired.
        let settings_observer = SettingsObserver::new(
            context.clone(),
            handler.clone(),
            Arc::new(|event| Err(unfinished_callback(event))),
        )?;
        settings_observer.register_constructor_settings()?;

        let keepalive = AutomaticOnOffKeepaliveTracker::new(
            context.clone(),
            handler.clone(),
        )?;
        let notifier = Arc::new(NetworkNotificationManager::new(
            context.clone(),
            previous.previous.telephony.clone(),
        )?);
        let qos = Arc::new(QosCallbackTracker::new(
            handler.clone(),
            previous
                .previous
                .prefix
                .requests
                .counters()
                .ordinary_counter(),
        ));
        let _resolver = context
            .content_resolver()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let daily_limit = settings.global(DAILY_LIMIT, 3)?;
        let _resolver = context
            .content_resolver()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let rate_limit_millis = rate_limit(&settings)?;
        let linger = LingerMonitor::new(
            context.clone(),
            notifier.clone(),
            daily_limit,
            rate_limit_millis,
        )?;

        let multipath = MultinetworkPolicyTracker::new(
            context.clone(),
            handler.clone(),
            settings.clone(),
            Some(Arc::new(|| {
                Err(CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "ConnectivityService updateAvoidBadWifi is unfinished",
                )))
            })),
        )?;
        let ranker = NetworkRanker::new(RankerConfiguration::new(
            multipath.actively_prefer_bad_wifi(),
        ));
        multipath.start(device_config)?;

        let dns = DnsManager::new(
            context.clone(),
            previous.previous.prefix.dns_resolver.clone(),
        )
        .map_err(native_context_sdk::Error::into_callback_failure)?;
        settings_observer.register_private_dns_settings()?;
        let no_service_network = NoServiceNetworkAgentInfo::new(
            context.clone(),
            previous.previous.prefix.linger_delay_ms,
            qos.clone(),
        )?;
        let dscp = match DscpPolicyTracker::new() {
            Ok(tracker) => Some(tracker),
            Err(error) => {
                native_log_output::error(
                    native_log_output::MAIN,
                    TAG,
                    "Unable to create DscpPolicyTracker",
                );
                let _ = error; // Original catch(ErrnoException) logs a fixed message only.
                None
            }
        };
        let ingress_rate_limit = ingress_rate_limit::read(&context, &settings)?;
        let companion_proxy = CompanionDeviceManagerProxyService::new(context.clone());
        if should_register_uid_frozen_callback(&context, device_config)? {
            let _activity_manager = context.activity_manager()?;
            return Err(Box::new(io::Error::new(
                io::ErrorKind::Unsupported,
                "ActivityManager UID-frozen direct-executor callback is unfinished",
            )));
        }

        let request_events = Arc::new(RequestEvents::new(
            &handler,
            previous.previous.prefix.requests.clone(),
            networks.clone(),
            previous.previous.prefix.flags.clone(),
        ));
        let binder = ConnectivityServiceBinder::new(
            context,
            previous.previous.app_ops.clone(),
            previous.previous.prefix.permission_monitor.clone(),
            previous.previous.prefix.requests.clone(),
            request_events.clone(),
            networks,
            handler,
            previous.previous.prefix.bpf.clone(),
        );
        let service = Arc::new(Self {
            previous,
            settings,
            device_config: device_config.clone(),
            system_ready: Mutex::new(false),
            dns_callback: Mutex::new(None),
            network_activity,
            settings_observer,
            keepalive,
            notifier,
            qos,
            linger,
            multipath,
            ranker,
            dns,
            no_service_network,
            dscp: Mutex::new(dscp),
            ingress_rate_limit,
            companion_proxy,
            request_events,
            binder,
        });
        service.binder.bind_service(Arc::downgrade(&service));
        Ok(service)
    }

    /// The same Binder identity that Initializer.onStart publishes as `connectivity`.
    pub fn as_binder(&self) -> binder::SpIBinder {
        self.binder.as_binder()
    }
}
