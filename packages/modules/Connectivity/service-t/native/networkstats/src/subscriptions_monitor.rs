// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsSubscriptionsMonitor: the original per-subscription RAT listener path.
//! NetworkStatsService owns this object and its delegate; the cached managers remain Context
//! objects and TelephonyRegistry retains its original Binder authority.
use native_context_sdk::{Context as NativeApplicationContext, SubscriptionManager as NativeContextSubscriptionManager, TelephonyManager as NativeContextTelephonyManager};
use native_framework::native_context_impl::NativeContextTelephonyManager as PlatformTelephonyManager;
use native_handler_runtime::{CallbackFailure, Handler};
use native_subscription_listener_sdk::OnSubscriptionsChangedListener;
use native_framework::native_telephony_callback::{DisplayInfo, TelephonyCallback};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}};

const NETWORK_TYPE_UNKNOWN: i32 = 0;
const NETWORK_TYPE_LTE: i32 = 13;
const NETWORK_TYPE_NR: i32 = 20;
const NETWORK_TYPE_5G_NSA: i32 = -2;
const OVERRIDE_NETWORK_TYPE_NR_NSA: i32 = 3;
const OVERRIDE_NETWORK_TYPE_NR_ADVANCED: i32 = 5;

/// Narrow original NetworkStatsService.Delegate. The service owns all scheduling and stats
/// authority; this monitor reports the same subscriber ID and collapsed type as the Java path.
pub trait RatTypeDelegate: Send + Sync {
    /// Reports one subscriber's collapsed RAT to the owning NetworkStatsService.
    fn on_collapsed_rat_type_changed(&self, subscriber_id: &str, collapsed_rat_type: i32)
        -> Result<(), CallbackFailure>;
}

/// The super() listener constructor's missing-Looper exception precedes both Context fetches.
pub enum ConstructionError {
    /// The original superclass listener constructor could not create its current-Looper Handler.
    Listener(CallbackFailure),
    /// A Context-cached SubscriptionManager or TelephonyManager lookup failed.
    Context(native_context_sdk::Error),
}
impl std::fmt::Display for ConstructionError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Listener(error) => error.fmt(out),
            Self::Context(error) => error.fmt(out),
        }
    }
}
impl std::fmt::Debug for ConstructionError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, out)
    }
}
impl std::error::Error for ConstructionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Listener(error) => Some(error),
            Self::Context(error) => Some(error),
        }
    }
}

struct RatTypeListener {
    sub_id: i32,
    subscriber_id: String,
    last_collapsed_rat_type: AtomicI32,
    delegate: Arc<dyn RatTypeDelegate>,
    log_debug: bool,
}
impl RatTypeListener {
    fn on_display_info_changed(&self, info: DisplayInfo) -> Result<(), CallbackFailure> {
        let network_type = if info.network_type == NETWORK_TYPE_LTE
            && matches!(info.override_network_type,
                OVERRIDE_NETWORK_TYPE_NR_NSA | OVERRIDE_NETWORK_TYPE_NR_ADVANCED) {
            NETWORK_TYPE_5G_NSA
        } else { info.network_type };
        let collapsed = collapsed_rat_type(network_type);
        let previous = self.last_collapsed_rat_type.load(Ordering::SeqCst);
        if collapsed == previous { return Ok(()); }
        if self.log_debug {
            native_log_output::debug(native_log_output::MAIN, "NetworkStats",
                &format!("subtype changed for sub({}): {} -> {}", self.sub_id, previous, collapsed));
        }
        self.last_collapsed_rat_type.store(collapsed, Ordering::SeqCst);
        self.delegate.on_collapsed_rat_type_changed(&self.subscriber_id, collapsed)
    }
    fn equals_key(&self, sub_id: i32, subscriber_id: &str) -> bool {
        self.sub_id == sub_id && self.subscriber_id == subscriber_id
    }
}

struct Registration { listener: Arc<RatTypeListener>, callback: TelephonyCallback }
struct MonitorInner {
    subscription: NativeContextSubscriptionManager,
    telephony: Option<NativeContextTelephonyManager>,
    handler: Handler,
    delegate: Arc<dyn RatTypeDelegate>,
    log_debug: bool,
    // Snapshot iteration and insertion/removal model CopyOnWriteArrayList. No guard crosses
    // Binder or delegate calls; a callback can reenter without a new lock-order inversion.
    listeners: Mutex<Vec<Arc<Registration>>>,
}
impl MonitorInner {
    fn snapshot(&self) -> Vec<Arc<Registration>> {
        self.listeners.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }
    fn telephony(&self) -> binder::Result<&NativeContextTelephonyManager> {
        self.telephony.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, None::<&str>))
    }
    fn on_subscriptions_changed(&self) -> binder::Result<()> {
        // The complete active-ID query and every IMSI lookup finish before any registration or
        // removal. Empty/unknown IMSI is skipped; the next notification may add it later.
        let mut filtered = Vec::new();
        for sub_id in self.subscription.complete_active_subscription_id_list()
            .map_err(native_context_sdk::Error::into_status)? {
            let id = self.telephony()?.create_for_subscription_id(sub_id)
                .subscriber_id()
                .map_err(native_context_sdk::Error::into_status)?;
            if let Some(id) = id.filter(|id| !id.is_empty()) { filtered.push((sub_id, id)); }
        }
        for (sub_id, subscriber_id) in &filtered {
            if self.snapshot().iter().any(|registration|
                registration.listener.equals_key(*sub_id, subscriber_id)) { continue; }
            let listener = Arc::new(RatTypeListener { sub_id: *sub_id,
                subscriber_id: subscriber_id.clone(),
                last_collapsed_rat_type: AtomicI32::new(NETWORK_TYPE_UNKNOWN),
                delegate: self.delegate.clone(), log_debug: self.log_debug });
            let callback_listener = listener.clone();
            let callback = TelephonyCallback::display_info(move |info|
                callback_listener.on_display_info_changed(info));
            let registration = Arc::new(Registration { listener, callback });
            self.listeners.lock().unwrap_or_else(|error| error.into_inner()).push(registration.clone());
            // Java adds locally before calling register, and leaves it added if registration
            // throws. RegistryManager retains its own exact partial state on that failure.
            let telephony = self.telephony()?.create_for_subscription_id(*sub_id);
            PlatformTelephonyManager::from_sdk(&telephony)
                .register_telephony_callback_with_handler_post(self.handler.clone(), &registration.callback)?;
            native_log_output::debug(native_log_output::MAIN, "NetworkStats",
                &format!("RAT type listener registered for sub {sub_id}"));
        }
        for registration in self.snapshot() {
            if !filtered.iter().any(|(sub_id, id)|
                registration.listener.equals_key(*sub_id, id)) {
                self.remove_listener(&registration)?;
            }
        }
        Ok(())
    }
    fn remove_listener(&self, registration: &Arc<Registration>) -> binder::Result<()> {
        let listener = &registration.listener;
        let telephony = self.telephony()?.create_for_subscription_id(listener.sub_id);
        PlatformTelephonyManager::from_sdk(&telephony)
            .unregister_telephony_callback(&registration.callback)?;
        native_log_output::debug(native_log_output::MAIN, "NetworkStats",
            &format!("RAT type listener unregistered for sub {}", listener.sub_id));
        let removed = {
            let mut list = self.listeners.lock().unwrap_or_else(|error| error.into_inner());
            list.iter().position(|item| Arc::ptr_eq(item, registration)).map(|index| list.remove(index))
        };
        drop(removed);
        // Original callback follows removal, even when the last type was already UNKNOWN.
        listener.delegate.on_collapsed_rat_type_changed(&listener.subscriber_id,
            NETWORK_TYPE_UNKNOWN).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}

/// One original monitor instance. Its subscription-listener object has stable identity across
/// duplicate start/stop calls and stays retained by the RegistryManager until removal.
#[derive(Clone)]
pub struct NetworkStatsSubscriptionsMonitor {
    inner: Arc<MonitorInner>,
    subscription_listener: OnSubscriptionsChangedListener,
}
impl NetworkStatsSubscriptionsMonitor {
    /// Constructs the superclass listener before Context fetches, preserving the original
    /// current-Looper check while retaining the caller's explicit callback-post Handler.
    pub fn new(context: &NativeApplicationContext, handler: Handler,
        delegate: Arc<dyn RatTypeDelegate>, log_debug: bool) -> Result<Self, ConstructionError> {
        let target = Arc::new(OnceCell::<Arc<MonitorInner>>::new());
        let callback_target = target.clone();
        // This is the Java super() side effect. It creates a Handler on the constructing
        // thread's current Looper despite the explicit post executor used at registration.
        let subscription_listener = OnSubscriptionsChangedListener::new(move || {
            callback_target.get().expect("monitor initialized before registration")
                .on_subscriptions_changed()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        }).map_err(ConstructionError::Listener)?;
        let subscription = context.subscription_manager().map_err(ConstructionError::Context)?;
        let telephony = context.telephony_manager().map_err(ConstructionError::Context)?;
        let inner = Arc::new(MonitorInner { subscription, telephony, handler, delegate,
            log_debug, listeners: Mutex::new(Vec::new()) });
        assert!(target.set(inner.clone()).is_ok(), "monitor initialized once");
        Ok(Self { inner, subscription_listener })
    }
    /// Original start only registers the same listener with the caller-supplied post executor.
    pub fn start(&self) -> binder::Result<()> {
        self.inner.subscription.add_on_subscriptions_changed_listener_with_handler_post(
            &self.inner.handler, &self.subscription_listener)
            .map_err(native_context_sdk::Error::into_status)
    }
    /// If subscription removal fails, Java never enters the per-subscription removal loop.
    pub fn stop(&self) -> binder::Result<()> {
        self.inner.subscription.remove_on_subscriptions_changed_listener(
            Some(&self.subscription_listener)).map_err(native_context_sdk::Error::into_status)?;
        for registration in self.inner.snapshot() { self.inner.remove_listener(&registration)?; }
        Ok(())
    }
    /// Returns the first matching subscriber's last collapsed RAT, or UNKNOWN when absent.
    pub fn get_rat_type_for_subscriber_id(&self, subscriber_id: &str) -> i32 {
        self.inner.snapshot().iter().find(|registration|
            registration.listener.subscriber_id == subscriber_id)
            .map_or(NETWORK_TYPE_UNKNOWN, |registration|
                registration.listener.last_collapsed_rat_type.load(Ordering::SeqCst))
    }
}

/// Exact Android 14 NetworkStatsManager.getCollapsedRatType value groups.
fn collapsed_rat_type(network_type: i32) -> i32 {
    match network_type {
        1 | 2 | 4 | 7 | 11 | 16 => 16, // GSM family
        3 | 5 | 6 | 8 | 9 | 10 | 12 | 14 | 15 | 17 => 3, // UMTS family
        13 | 18 => 13, // LTE and IWLAN
        NETWORK_TYPE_NR => NETWORK_TYPE_NR,
        NETWORK_TYPE_5G_NSA => NETWORK_TYPE_5G_NSA,
        _ => NETWORK_TYPE_UNKNOWN,
    }
}
