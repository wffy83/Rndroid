// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original `com.android.server.connectivity.MultipathPolicyTracker` owner.
//! Construction is separate from `start`: no Connectivity API is touched by the constructor.

#[cfg(not(native_services_image))]
extern crate self as native_multipath_policy_tracker;

use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_connectivity_manager_client::{NetworkCallback, NetworkCallbackHandle};
use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
    ContentObserverRegistration, ContentUri, NativeContentObserverTransport,
    NativeContentResolver};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextConnectivityManager,
    NativeContextNetworkPolicyManager, NativeContextNetworkStatsManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::IntentFilter;
use native_network_client::Network;
use native_network_request_client::{NetworkCapabilities, NetworkRequestBuilder};
use native_framework::native_network_policy_manager_client::{NetworkPolicyListener, NetworkPolicyListenerHandle};
use std::io;
use std::sync::{Arc, Mutex, Weak};

struct SettingsObserver {
    // ContentObserver(Handler) captures exactly NPMS's existing NetworkPolicy Handler.
    _handler: Handler,
    owner: Weak<Fields>,
}

#[derive(Clone)]
struct ConfigChangeReceiver(Weak<Fields>);
impl NativeBroadcastReceiver for ConfigChangeReceiver {
    fn on_receive(&mut self, _delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        if let Some(owner) = self.0.upgrade() { owner.update_all_multipath_budgets()?; }
        Ok(())
    }
}

const MULTIPATH_SETTING_URI: &str =
    "content://settings/global/network_default_daily_multipath_quota_bytes";
const CONFIGURATION_CHANGED: &str = "android.intent.action.CONFIGURATION_CHANGED";
const TAG: &str = "MultipathPolicyTracker";

#[allow(dead_code)] // Original retained constructor fields are read by the gated start path.
struct Fields {
    context: NativeApplicationContext,
    user_all_context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    handler: Handler,
    resolver: NativeContentResolver,
    settings_observer: SettingsObserver,
    config_change_receiver: ConfigChangeReceiver,
    connectivity: Mutex<Option<NativeContextConnectivityManager>>,
    network_policy: Mutex<Option<NativeContextNetworkPolicyManager>>,
    stats: Mutex<Option<NativeContextNetworkStatsManager>>,
    mobile_callback: Mutex<Option<NetworkCallbackHandle>>,
    policy_listener: Mutex<Option<NetworkPolicyListenerHandle>>,
    observer_transport: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    observer_registration: Mutex<Option<ContentObserverRegistration>>,
    receiver_registration: Mutex<Option<NativeRegisteredReceiver>>,
    budget_handler: TypedHandler<BudgetEvent>,
}

struct BudgetEvent(Weak<Fields>);
struct BudgetDispatcher;
impl TypedEventDispatcher<BudgetEvent> for BudgetDispatcher {
    fn dispatch(&self, event: BudgetEvent) {
        self.try_dispatch(event).expect("Multipath budget update callback failed");
    }
    fn try_dispatch(&self, event: BudgetEvent) -> Result<(), CallbackFailure> {
        let Some(owner) = event.0.upgrade() else { return Ok(()); };
        owner.update_all_multipath_budgets()
    }
}

impl Fields {
    fn update_all_multipath_budgets(&self) -> Result<(), CallbackFailure> {
        // No MultipathTracker can exist before MobileCallback.onCapabilitiesChanged builds
        // one. That nonempty path remains explicitly gated at its real callback entry.
        Ok(())
    }
}

struct MultipathPolicyListener(Weak<Fields>);
impl NetworkPolicyListener for MultipathPolicyListener {
    fn on_metered_ifaces_changed(&self, _ifaces: Option<Vec<Option<Vec<u16>>>>)
        -> Result<(), CallbackFailure> {
        let Some(owner) = self.0.upgrade() else { return Ok(()); };
        let event = BudgetEvent(Arc::downgrade(&owner));
        match owner.budget_handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

struct MobileCallback(Weak<Fields>);
impl NetworkCallback for MobileCallback {
    fn on_available(&self, _network: Network) -> Result<(), CallbackFailure> {
        // The original subclass leaves this base callback unchanged.
        Ok(())
    }
    fn on_capabilities_changed(&self, _network: Network,
        _capabilities: NetworkCapabilities) -> Result<(), CallbackFailure> {
        let _owner = self.0.upgrade().ok_or_else(|| CallbackFailure::new(
            io::Error::new(io::ErrorKind::Other, "Multipath callback after owner release")))?;
        // This branch constructs one MultipathTracker with the real mobile subId, subscriberId,
        // UsageCallback and quota. No live NetworkAgent producer reaches it in this product yet.
        Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
            "MultipathTracker mobile NetworkCapabilities consumer is unpaired")))
    }
    fn on_lost(&self, _network: Network) -> Result<(), CallbackFailure> {
        // mMultipathTrackers remains empty until a real capabilities callback can insert one.
        Ok(())
    }
}

/// NPMS retains this same tracker from construction through its later `initService.start()`.
#[derive(Clone)]
#[allow(dead_code)] // Same retained tracker instance is consumed when initService/start is paired.
pub struct MultipathPolicyTracker(Arc<Fields>);

impl MultipathPolicyTracker {
    /// Original constructor order: createContextAsUser(ALL,0), store Handler, then read
    /// ContentResolver and allocate observer and receiver. The Java BestClock wrapper
    /// performs no time read here; its first actual consumer belongs to the gated quota/start
    /// path, so no inert Native clock value is stored as a substitute.
    pub fn new(context: NativeApplicationContext, handler: Handler,
        activity_thread: Arc<NativeSystemActivityThread>) -> Result<Self, String> {
        let user_all_context = context.create_system_context_for_all_users();
        let resolver = context.content_resolver()?;
        let fields = Arc::new_cyclic(|weak| Fields {
            context,
            user_all_context,
            activity_thread,
            handler: handler.clone(),
            resolver,
            settings_observer: SettingsObserver {
                _handler: handler.clone(),
                owner: weak.clone(),
            },
            config_change_receiver: ConfigChangeReceiver(weak.clone()),
            connectivity: Mutex::new(None),
            network_policy: Mutex::new(None),
            stats: Mutex::new(None),
            mobile_callback: Mutex::new(None),
            policy_listener: Mutex::new(None),
            observer_transport: Mutex::new(None),
            observer_registration: Mutex::new(None),
            receiver_registration: Mutex::new(None),
            budget_handler: handler.typed(Arc::new(BudgetDispatcher)),
        });
        Ok(Self(fields))
    }

    /// `start` is invoked only from NPMS's later `initService`, not its constructor. It must
    /// register mobile network/policy/Settings/broadcast listeners as one original batch.
    pub fn start(&self) -> Result<(), CallbackFailure> {
        let connectivity = self.0.context.connectivity_manager()?;
        *self.0.connectivity.lock().unwrap_or_else(|e| e.into_inner()) =
            connectivity.clone();
        let network_policy = self.0.context.network_policy_manager()?;
        *self.0.network_policy.lock().unwrap_or_else(|e| e.into_inner()) =
            network_policy.clone();
        let stats = self.0.context.network_stats_manager()?;
        *self.0.stats.lock().unwrap_or_else(|e| e.into_inner()) = stats;

        let mut builder = NetworkRequestBuilder::new();
        builder.add_capability(12).map_err(CallbackFailure::new)?; // INTERNET
        builder.add_transport(0).map_err(CallbackFailure::new)?; // CELLULAR
        let request = builder.build();
        let callback = NetworkCallbackHandle::new(Arc::new(MobileCallback(Arc::downgrade(&self.0))));
        // Java assigns mMobileNetworkCallback before its synchronous registration. A failure
        // retains that field and does not run the later listener/observer registrations.
        *self.0.mobile_callback.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(callback.clone());
        connectivity.ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
            "MultipathPolicyTracker ConnectivityManager was null")))?
            .register_network_callback_on_handler(&request, &callback,
            &self.0.handler)?;
        let listener = NetworkPolicyListenerHandle::new(Arc::new(
            MultipathPolicyListener(Arc::downgrade(&self.0))));
        // Java stores mPolicyListener before its synchronous NPM registration. A later
        // Settings/receiver failure retains this same listener Binder for shutdown.
        *self.0.policy_listener.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(listener.clone());
        network_policy.ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
            "MultipathPolicyTracker NetworkPolicyManager was null")))?
            .register_listener(&listener)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let uri = ContentUri::parse(MULTIPATH_SETTING_URI).map_err(CallbackFailure::new)?;
        let weak = self.0.settings_observer.owner.clone();
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.0.handler),
            Arc::new(move |change: ContentObserverChange| {
                let Some(owner) = weak.upgrade() else { return Ok(()); };
                if change.uris.is_empty() {
                    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                        "Should never be reached.", None);
                    return Ok(());
                }
                for changed in change.uris {
                    if changed != uri {
                        native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                            &format!("Unexpected settings observation: {changed:?}"), None);
                    }
                    owner.update_all_multipath_budgets()?;
                }
                Ok(())
            }),
        ).map_err(CallbackFailure::new)?;
        *self.0.observer_transport.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(observer.clone());
        let target_uri = ContentUri::parse(MULTIPATH_SETTING_URI).map_err(CallbackFailure::new)?;
        let registration = self.0.resolver.register_content_observer(
            native_framework::native_content_adapter::framework_content_service()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?,
            &target_uri, false, observer, self.0.context.registration_user_id(),
            self.0.context.application_target_sdk().map_err(|error|
                CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?,
        ).map_err(CallbackFailure::new)?;
        *self.0.observer_registration.lock().unwrap_or_else(|e| e.into_inner()) = registration;
        let mut filter = IntentFilter::default();
        filter.add_action(CONFIGURATION_CHANGED);
        let (receiver, _sticky) = self.0.activity_thread.register_receiver_on_handler(
            Box::new(self.0.config_change_receiver.clone()), ReceiverRegistrationSpec {
                filter,
                package_name: self.0.user_all_context.package_name(),
                feature_id: self.0.user_all_context.attribution_tag().map(str::to_owned),
                receiver_id: None,
                required_permission: None,
                user_id: self.0.user_all_context.registration_user_id(),
                flags: 0,
            }, &self.0.handler).map_err(CallbackFailure::new)?;
        *self.0.receiver_registration.lock().unwrap_or_else(|e| e.into_inner()) = Some(receiver);
        // Original start returns after registrations. A mobile capabilities callback builds a
        // real per-network tracker on its Handler and remains explicitly gated at that entry;
        // an absent current mobile network is not a synthetic tracker or a start failure.
        Ok(())
    }

    /// Original shutdown order: CM callback, NPM listener, per-network trackers, Settings
    /// observer, then all-user configuration receiver. A failed step stops the sequence.
    pub fn shutdown(&self) -> Result<(), CallbackFailure> {
        let callback = self.0.mobile_callback.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(callback) = callback {
            let cm = self.0.connectivity.lock().unwrap_or_else(|e| e.into_inner()).clone()
                .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                    "MultipathPolicyTracker ConnectivityManager was null")))?;
            cm.unregister_network_callback(&callback)?;
            *self.0.mobile_callback.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        let listener = self.0.policy_listener.lock().unwrap_or_else(|e| e.into_inner()).clone()
            .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "MultipathPolicyTracker policy listener was null")))?;
        let manager = self.0.network_policy.lock().unwrap_or_else(|e| e.into_inner()).clone()
            .ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "MultipathPolicyTracker NetworkPolicyManager was null")))?;
        manager.unregister_listener(&listener)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        // The actual tracker map remains empty until the nonempty mobile capabilities producer
        // can construct and retain a MultipathTracker; that entry is explicitly gated.
        let registration = self.0.observer_registration.lock()
            .unwrap_or_else(|e| e.into_inner()).take();
        if let Some(registration) = registration {
            registration.unregister().map_err(CallbackFailure::new)?;
        }
        let receiver = self.0.receiver_registration.lock()
            .unwrap_or_else(|e| e.into_inner()).take();
        if let Some(receiver) = receiver {
            receiver.unregister_typed().map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
}
