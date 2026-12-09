// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! MultinetworkPolicyTracker's constructor-time settings and selected-package resource state.
//! `start` additionally registers its ContentObserver, all-user receiver, Telephony callback and
//! DeviceConfig listener; those original callbacks are paired with the shared owners before CS
//! publication, rather than being treated as absent because the initial subscription ID is -1.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::connectivity_resources::{ConnectivityResources, ConnectivityResourcesError};
use native_context_sdk::{
    BroadcastDelivery, BroadcastPendingResult, Error as ContextReceiverError, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject,
    ReceiverCallbackError, ReceiverRegistrationSpec,
};
use native_context_sdk::{
    Error as ContentError, ContentObserverChange, ContentService, ContentUri,
    NativeContentObserverTransport, ContentResolver as NativeContentResolver,
};
use native_settings_int_sdk::NativeSettingsIntClient;
use native_context_sdk::{Context as NativeApplicationContext};
use native_device_config_read::{NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_context_sdk::IntentFilter;
use native_system_resources_client::ResourceReadError;
use native_framework::native_context_impl::NativeContextTelephonyManager;
use native_framework::native_telephony_callback::TelephonyCallback;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const NETWORK_AVOID_BAD_WIFI: &str = "network_avoid_bad_wifi";
const NETWORK_METERED_MULTIPATH_PREFERENCE: &str = "network_metered_multipath_preference";
const INVALID_SUBSCRIPTION_ID: i32 = -1;
const CONFIGURATION_CHANGED: &str = "android.intent.action.CONFIGURATION_CHANGED";
const DEVICE_CONFIG_NAMESPACE: &str = "connectivity";

/// The original ContentResolver, Settings, selected APK and sub-ID resource failures remain
/// separate. A valid-subscription/phone result has not been substituted for the initial -1.
#[derive(Debug)]
pub enum MultinetworkPolicyError {
    /// Context.getContentResolver failed.
    Resolver(ContentError),
    /// Settings.Global.getString failed on the same retained resolver.
    Settings(CallbackFailure),
    /// ConnectivityResources could not select its original system APK.
    ResourcePackage(ConnectivityResourcesError),
    /// SubscriptionManager.getResourcesForSubId failed.
    SubscriptionResources(ResourceReadError),
    /// The selected resource integer was absent or had the wrong type.
    ResourceRead(ResourceReadError),
    /// Original Settings URI/ContentObserver construction or registration failed.
    Content(ContentError),
    /// LoadedApk target SDK or original Context receiver registration failed.
    Context(ContentError),
    /// Original TelephonyManager callback registration failed.
    Telephony(ContentError),
    /// Original DeviceConfig listener registration failed.
    DeviceConfig(binder::Status),
    /// Original Context.registerReceiverForAllUsers or unregisterReceiver failed.
    Receiver(ContextReceiverError),
    /// ConnectivityService's original avoid-bad-WiFi Runnable failed on the CS Handler.
    Callback(CallbackFailure),
}
impl fmt::Display for MultinetworkPolicyError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Resolver(error) => write!(output, "MPT ContentResolver: {error}"),
            Self::Settings(error) => write!(output, "MPT Settings.Global: {error}"),
            Self::ResourcePackage(error) => write!(output, "MPT ConnectivityResources: {error}"),
            Self::SubscriptionResources(error) => {
                write!(output, "MPT subscription Resources: {error}")
            }
            Self::ResourceRead(error) => write!(output, "MPT overlay integer: {error}"),
            Self::Content(error) => write!(output, "MPT ContentObserver: {error}"),
            Self::Context(error) => write!(output, "MPT Context: {error}"),
            Self::Telephony(error) => write!(output, "MPT TelephonyCallback: {error}"),
            Self::DeviceConfig(error) => write!(output, "MPT DeviceConfig: {error}"),
            Self::Receiver(error) => write!(output, "MPT receiver: {error}"),
            Self::Callback(error) => write!(output, "MPT avoid-bad-WiFi callback: {error}"),
        }
    }
}
impl std::error::Error for MultinetworkPolicyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Resolver(error) => Some(error),
            Self::Settings(error) => Some(error),
            Self::SubscriptionResources(error) => Some(error),
            Self::ResourcePackage(error) => Some(error),
            Self::ResourceRead(error) => Some(error),
            Self::Content(error) => Some(error),
            Self::Context(error) => Some(error),
            Self::Telephony(error) => Some(error),
            Self::DeviceConfig(error) => Some(error),
            Self::Receiver(error) => Some(error),
            Self::Callback(error) => Some(error),
        }
    }
}

impl MultinetworkPolicyError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Resolver(error) | Self::Context(error) | Self::Content(error)
                | Self::Telephony(error) | Self::Receiver(error) => error.into_callback_failure(),
            Self::Settings(error) | Self::Callback(error) => error,
            Self::DeviceConfig(error) => native_binder_failure_sdk::status_to_callback_failure(error),
            Self::ResourcePackage(error) => error.into_callback_failure(),
            Self::ResourceRead(error) | Self::SubscriptionResources(error) =>
                crate::connectivity_resources::resource_read_failure(error),
        }
    }
}

fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error { HandlerError::CallbackFailed(original) => original,
        other => CallbackFailure::new(other) }
}

/// Original fields shared by the tracker and its independently registered callback objects.
/// The ContentService, Context receiver, Registry and DeviceConfig registrations may outlive a
/// failed enclosing ConnectivityService construction; they must retain this state in that case.
struct State {
    context: NativeApplicationContext,
    handler: Handler,
    settings: NativeSettingsIntClient,
    resolver: NativeContentResolver,
    resources: ConnectivityResources,
    avoid_bad_wifi: AtomicBool,
    actively_prefer_bad_wifi: AtomicBool,
    metered_multipath_preference: AtomicI32,
    active_sub_id: AtomicI32,
    // Original test override remains zero on the admitted production path. Its setter and
    // override-time query are not implemented yet; retaining this field is not coverage.
    #[allow(dead_code)]
    test_allow_bad_wifi_until_ms: AtomicI64,
    avoid_bad_wifi_callback: Option<Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>>,
}

/// The original observer and receiver are allocated in the constructor, then registered in
/// `start` in Settings → broadcast → Telephony → DeviceConfig order.
pub struct MultinetworkPolicyTracker {
    state: Arc<State>,
    settings_uris: [ContentUri; 2],
    observer: Arc<NativeContentObserverTransport>,
    broadcast_receiver: NativeBroadcastReceiverObject,
    content_service: Mutex<Option<ContentService>>,
    telephony_callbacks: Mutex<Vec<TelephonyCallback>>,
    device_config_registrations: Mutex<Vec<NativeDeviceConfigListenerRegistration>>,
}

struct ConfigurationReceiver(Arc<State>);
impl NativeBroadcastReceiver for ConfigurationReceiver {
    fn on_receive(
        &self,
        _receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        _delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult,
        _actual_outer: &native_application_abi::Reference,
    ) -> Result<(), ReceiverCallbackError> {
        self.0
            .reevaluate_internal()
            .map_err(|error| ReceiverCallbackError::Original(error.into_callback_failure()))
    }
}

impl MultinetworkPolicyTracker {
    /// Constructor's externally observable order: retain lazy ConnectivityResources, fetch the
    /// Context resolver, then updateAvoidBadWifi followed by updateMeteredMultipathPreference.
    /// A new configuration Context is created for each invalid-sub-ID resource read actually
    /// reached; a setting can short-circuit the first read.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
        settings: NativeSettingsIntClient,
        avoid_bad_wifi_callback: Option<Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>>,
    ) -> Result<Self, MultinetworkPolicyError> {
        let resources = ConnectivityResources::new(context.clone());
        let settings_uris = [
            ContentUri::parse(format!(
                "content://settings/global/{NETWORK_AVOID_BAD_WIFI}"
            ))
            .map_err(MultinetworkPolicyError::Content)?,
            ContentUri::parse(format!(
                "content://settings/global/{NETWORK_METERED_MULTIPATH_PREFERENCE}"
            ))
            .map_err(MultinetworkPolicyError::Content)?,
        ];
        let resolver = context
            .content_resolver()
            .map_err(MultinetworkPolicyError::Resolver)?;
        let state = Arc::new(State {
            context,
            handler,
            settings,
            resolver,
            resources,
            avoid_bad_wifi: AtomicBool::new(true),
            actively_prefer_bad_wifi: AtomicBool::new(false),
            metered_multipath_preference: AtomicI32::new(0),
            active_sub_id: AtomicI32::new(INVALID_SUBSCRIPTION_ID),
            test_allow_bad_wifi_until_ms: AtomicI64::new(0),
            avoid_bad_wifi_callback,
        });
        let changed = state.clone();
        let observed_uris = settings_uris.clone();
        let observer = NativeContentObserverTransport::new_fallible_direct_original(
            Arc::new(move |change: ContentObserverChange| {
                if change.uris.is_empty() {
                    native_log_wtf::wtf_message(
                        native_log_wtf::SYSTEM,
                        "MultinetworkPolicyTracker",
                        "Should never be reached.",
                    )
                    .map_err(|error| error.into_callback_failure())?;
                    return Ok(());
                }
                for uri in &change.uris {
                    if !observed_uris.contains(uri) {
                        native_log_wtf::wtf_message(
                            native_log_wtf::SYSTEM,
                            "MultinetworkPolicyTracker",
                            &format!("Unexpected settings observation: {}", uri.encoded()),
                        )
                        .map_err(|error| error.into_callback_failure())?;
                    }
                    changed.reevaluate().map_err(handler_failure)?;
                }
                Ok(())
            }),
        )
        .map_err(MultinetworkPolicyError::Content)?;
        let broadcast_receiver =
            NativeBroadcastReceiverObject::new(
                "android.net.connectivity.com.android.server.connectivity.MultinetworkPolicyTracker$1",
                Box::new(ConfigurationReceiver(state.clone())));
        state.update_avoid_bad_wifi()?;
        state.update_metered_multipath_preference()?;
        Ok(Self {
            state,
            settings_uris,
            observer,
            broadcast_receiver,
            content_service: Mutex::new(None),
            telephony_callbacks: Mutex::new(Vec::new()),
            device_config_registrations: Mutex::new(Vec::new()),
        })
    }

    /// Registers the two Settings observers, the all-user configuration receiver, the active
    /// data subscription callback, then DeviceConfig, and finally posts one reevaluation. A
    /// failure does not roll back registrations already accepted by their original owners.
    pub fn start(
        &self,
        device_config: &SystemServerDeviceConfig,
    ) -> Result<(), MultinetworkPolicyError> {
        let target_sdk = self
            .state
            .context
            .application_target_sdk()
            .map_err(MultinetworkPolicyError::Context)?;
        let content_service = self.state.resolver.retained_service()
            .map_err(MultinetworkPolicyError::Content)?;
        *self
            .content_service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(content_service.clone());
        for uri in &self.settings_uris {
            self.state
                .resolver
                .register_retained_content_observer(
                    &content_service,
                    uri,
                    false,
                    self.observer.clone(),
                    self.state.context.user_id() as i32,
                    target_sdk,
                )
                .map_err(MultinetworkPolicyError::Content)?;
        }

        let mut filter = IntentFilter::default();
        filter.add_action(CONFIGURATION_CHANGED);
        let _sticky = self.state.context.register_receiver_for_all_users(&self.broadcast_receiver,
            ReceiverRegistrationSpec {
                filter,
                required_permission: None,
                flags: 0,
            }, Some(&self.state.handler))
            .map_err(MultinetworkPolicyError::Receiver)?;

        let telephony = self
            .state
            .context
            .telephony_manager()
            .map_err(MultinetworkPolicyError::Telephony)?
            .ok_or_else(|| {
                MultinetworkPolicyError::Telephony(ContentError::Original(
                    native_context_sdk::null_pointer_failure()))
            })?;
        let changed = self.state.clone();
        let callback = TelephonyCallback::active_data_subscription_id(move |sub_id| {
            changed.active_sub_id.store(sub_id, Ordering::SeqCst);
            changed.reevaluate_internal().map_err(MultinetworkPolicyError::into_callback_failure)
        });
        NativeContextTelephonyManager::from_sdk(&telephony)
            .register_telephony_callback(self.state.handler.clone(), &callback)
            .map_err(ContentError::Framework)
            .map_err(MultinetworkPolicyError::Telephony)?;
        self.telephony_callbacks
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(callback);

        let changed = self.state.clone();
        let registration = device_config
            .register_handler_namespace_listener(
                DEVICE_CONFIG_NAMESPACE,
                HandlerExecutor::new(&self.state.handler),
                Arc::new(move |_| changed.reevaluate_internal().map_err(MultinetworkPolicyError::into_callback_failure)),
            )
            .map_err(MultinetworkPolicyError::DeviceConfig)?;
        self.device_config_registrations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(registration);
        self.state
            .reevaluate()
            .map_err(|error| MultinetworkPolicyError::Callback(handler_failure(error)))
    }

    /// Original shutdown unregisters only its one ContentObserver and broadcast receiver.
    /// Telephony and DeviceConfig registrations intentionally remain with their owners.
    pub fn shutdown(&self) -> Result<(), MultinetworkPolicyError> {
        if let Some(service) = self
            .content_service
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
        {
            self.state
                .resolver
                .unregister_retained_content_observer(&service, &self.observer)
                .map_err(MultinetworkPolicyError::Content)?;
        }
        self.state.context
            .unregister_receiver(&self.broadcast_receiver)
            .map_err(MultinetworkPolicyError::Receiver)?;
        Ok(())
    }

    /// Volatile value read by NetworkRanker immediately after construction.
    pub fn actively_prefer_bad_wifi(&self) -> bool {
        self.state.actively_prefer_bad_wifi.load(Ordering::SeqCst)
    }
}

impl State {
    fn configured_integer(&self, id: u32) -> Result<i32, MultinetworkPolicyError> {
        let sub_id = self.active_sub_id.load(Ordering::SeqCst);
        let selected = self
            .resources
            .get_resources_context()
            .map_err(MultinetworkPolicyError::ResourcePackage)?;
        let resources = selected
            .subscription_resources_for_sub_id(sub_id, false)
            .map_err(MultinetworkPolicyError::SubscriptionResources)?;
        resources
            .ok_or_else(|| MultinetworkPolicyError::Callback(
                native_context_sdk::null_pointer_failure()))?
            .integer(id)
            .map_err(MultinetworkPolicyError::ResourceRead)
    }

    /// Original setting short-circuits the resource query when its value is exactly "1".
    fn update_avoid_bad_wifi(&self) -> Result<bool, MultinetworkPolicyError> {
        let setting = self
            .settings
            .global_string(NETWORK_AVOID_BAD_WIFI)
            .map_err(MultinetworkPolicyError::Settings)?;
        let avoid = if setting.as_deref() == Some("1") {
            true
        } else {
            self.configured_integer(crate::resource_ids::CONFIG_NETWORKAVOIDBADWIFI)? != 0
        };
        // API 34 SdkLevel.isAtLeastU: deviceConfigActivelyPreferBadWifi returns true without
        // querying DeviceConfig or the old config_activelyPreferBadWifi overlay.
        let old_avoid = self.avoid_bad_wifi.swap(avoid, Ordering::SeqCst);
        let old_active = self.actively_prefer_bad_wifi.swap(true, Ordering::SeqCst);
        Ok(avoid != old_avoid || !old_active)
    }

    /// Invalid or missing Settings.Global text falls back to the original sub-ID resource.
    fn update_metered_multipath_preference(&self) -> Result<(), MultinetworkPolicyError> {
        let setting = self
            .settings
            .global_string(NETWORK_METERED_MULTIPATH_PREFERENCE)
            .map_err(MultinetworkPolicyError::Settings)?;
        let value = setting.as_deref().and_then(|text| {
            native_decimal_parse::i32_from_utf16(&text.to_utf16_vec())
        });
        let value = match value {
            Some(value) => value,
            None => self.configured_integer(
                crate::resource_ids::CONFIG_NETWORKMETEREDMULTIPATHPREFERENCE,
            )?,
        };
        self.metered_multipath_preference
            .store(value, Ordering::SeqCst);
        Ok(())
    }

    fn reevaluate_internal(&self) -> Result<(), MultinetworkPolicyError> {
        if self.update_avoid_bad_wifi()? {
            if let Some(callback) = &self.avoid_bad_wifi_callback {
                callback().map_err(MultinetworkPolicyError::Callback)?;
            }
        }
        self.update_metered_multipath_preference()
    }

    fn reevaluate(self: &Arc<Self>) -> Result<(), HandlerError> {
        let state = self.clone();
        crate::handler_messages::post(&self.handler, move || {
            state.reevaluate_internal().map_err(MultinetworkPolicyError::into_callback_failure)
        })
    }
}
