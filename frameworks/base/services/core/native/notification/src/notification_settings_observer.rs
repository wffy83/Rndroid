// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! `NotificationManagerService.SettingsObserver` at third-party-apps-can-start.
//! It owns one ContentObserver identity and eight retained registrations, while all NMS
//! settings state and observable effects remain in the original NMS owner. The registered
//! Binder transport and Handler turns retain the observer's outer NMS, as in Java, without
//! making NMS's own observer field part of an unreclaimable Rust Arc cycle.

use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentError, ContentObserverChange, ContentObserverTransport,
    ContentUri, NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

const USER_ALL: i32 = -1;
const USER_CURRENT: i32 = -2;

/// The original NMS fields, PreferencesHelper, UserProfiles and Archive effects. Each method
/// runs synchronously on the observer's Handler turn, in the Java `update` branch order.
pub(in crate::notification_manager_service) trait SettingsObserverEffects: Send + Sync {
    /// Compare the original mNotificationPulseEnabled, write it when changed, then call
    /// updateNotificationPulse only on that change.
    fn apply_pulse_enabled(&self, enabled: bool) -> Result<(), CallbackFailure>;
    /// Read the live mMaxPackageEnqueueRate immediately before Global.getFloat's default arg.
    fn current_max_enqueue_rate(&self) -> f32;
    /// The original plain mMaxPackageEnqueueRate assignment, including unchanged values.
    fn set_max_enqueue_rate(&self, value: f32);
    fn update_badging(&self) -> Result<(), CallbackFailure>;
    fn update_bubbles(&self) -> Result<(), CallbackFailure>;
    /// mUserProfiles.getCurrentProfileIds returns its current, ordered IntArray contents.
    fn current_profile_ids(&self) -> Vec<i32>;
    fn history_enabled(&self, user_id: i32, enabled: bool) -> Result<(), CallbackFailure>;
    fn update_media(&self) -> Result<(), CallbackFailure>;
    fn update_lockscreen_private(&self) -> Result<(), CallbackFailure>;
    fn update_lockscreen_show(&self) -> Result<(), CallbackFailure>;
}

/// The original registration may fail before `update(null)`; keep registration and owner
/// callback failures distinct until NMS's phase boundary consumes the error.
#[derive(Debug)]
pub(in crate::notification_manager_service) enum NotificationSettingsObserverError {
    Content(ContentError),
    Effect(CallbackFailure),
    /// Existing Context getter has only an opaque String diagnostic, not a proven Java class.
    Context(String),
}

impl NotificationSettingsObserverError {
    /// NMS's existing phase callback carries a shared Runtime failure. Content's own typed
    /// conversion retains any original Binder/producer Throwable instead of rewrapping it.
    pub(in crate::notification_manager_service) fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Content(error) => error.into_callback_failure(),
            Self::Effect(error) => error,
            Self::Context(message) => {
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
            }
        }
    }
}

impl std::fmt::Display for NotificationSettingsObserverError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Content(error) => error.fmt(output),
            Self::Effect(error) => error.fmt(output),
            Self::Context(message) => output.write_str(message),
        }
    }
}

impl std::error::Error for NotificationSettingsObserverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Content(error) => Some(error),
            Self::Effect(error) => Some(error),
            Self::Context(_) => None,
        }
    }
}

// The Java instance field initializers call getUriFor in this declaration order, which differs
// from observe() registration order. These are Settings' fixed CONTENT_URI/appendPath results;
// ContentUri is only the transport value, never an NMS-owned URI or Settings cache.
struct ObserverUris {
    badging: ContentUri,
    bubbles: ContentUri,
    pulse: ContentUri,
    rate: ContentUri,
    history: ContentUri,
    media: ContentUri,
    lock_private: ContentUri,
    lock_show: ContentUri,
}

impl ObserverUris {
    fn new() -> Result<Self, ContentError> {
        Ok(Self {
            badging: ContentUri::parse("content://settings/secure/notification_badging")?,
            bubbles: ContentUri::parse("content://settings/secure/notification_bubbles")?,
            pulse: ContentUri::parse("content://settings/system/notification_light_pulse")?,
            rate: ContentUri::parse("content://settings/global/max_notification_enqueue_rate")?,
            history: ContentUri::parse("content://settings/secure/notification_history_enabled")?,
            media: ContentUri::parse("content://settings/global/qs_media_controls")?,
            lock_private: ContentUri::parse(
                "content://settings/secure/lock_screen_allow_private_notifications",
            )?,
            lock_show: ContentUri::parse(
                "content://settings/secure/lock_screen_show_notifications",
            )?,
        })
    }

    fn registration_order(&self) -> [&ContentUri; 8] {
        [
            &self.badging,
            &self.pulse,
            &self.rate,
            &self.bubbles,
            &self.history,
            &self.media,
            &self.lock_private,
            &self.lock_show,
        ]
    }
}

struct ObserverData {
    context: NativeApplicationContext,
    settings: NativeSettingsIntClient,
    uris: ObserverUris,
    effects: Weak<dyn SettingsObserverEffects>,
}

// This is the original ContentObserver.Transport -> SettingsObserver -> anonymous-inner outer
// reference. Only the registered Binder/queued Handler callback owns it strongly. NMS's
// mSettingsObserver field owns ObserverData but has no strong edge back to this runtime.
struct RegisteredObserver {
    data: Arc<ObserverData>,
    outer: Mutex<Option<Arc<dyn SettingsObserverEffects>>>,
}

impl RegisteredObserver {
    fn retain_outer(&self, outer: Arc<dyn SettingsObserverEffects>) {
        let previous = self
            .outer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(outer);
        drop(previous);
    }

    fn release_outer(&self) {
        let previous = self
            .outer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(previous);
    }

    fn on_change(&self, change: ContentObserverChange) -> Result<(), CallbackFailure> {
        // Clone the original outer reference, then end this Native lock before running any
        // Settings read or NMS callback. The queued Handler turn keeps this runtime alive.
        let outer = self
            .outer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .expect("registered ContentObserver retains its NMS outer")
            .clone();
        // ContentObserver's collection overload dispatches each URI in wire order. This Java
        // subclass ignores the callback userId and dispatches on its original WorkerHandler.
        for uri in &change.uris {
            self.data.update(Some(uri), outer.as_ref())?;
        }
        Ok(())
    }
}

pub(in crate::notification_manager_service) struct NotificationSettingsObserver {
    data: Arc<ObserverData>,
    // Before the first successful or possibly-committed registration, this field preserves the
    // Java observer's transport identity. Once Binder may own it, relinquish this NMS strong
    // edge to prevent NMS -> observer -> transport -> NMS cycling.
    bootstrap_transport: Mutex<Option<Arc<dyn ContentObserverTransport>>>,
    transport: Weak<dyn ContentObserverTransport>,
    registered: Weak<RegisteredObserver>,
    registration_may_have_escaped: AtomicBool,
}

impl NotificationSettingsObserver {
    /// NMS onStart's `new SettingsObserver(mHandler)`: the URI fields are initialized now,
    /// but Context resolver registration and the first update wait for phase 600 `observe()`.
    pub(in crate::notification_manager_service) fn new(
        context: NativeApplicationContext,
        settings: NativeSettingsIntClient,
        handler: &Handler,
        effects: Weak<dyn SettingsObserverEffects>,
    ) -> Result<Arc<Self>, ContentError> {
        let uris = ObserverUris::new()?;
        let data = Arc::new(ObserverData {
            context,
            settings,
            uris,
            effects,
        });
        let registered = Arc::new(RegisteredObserver {
            data: data.clone(),
            outer: Mutex::new(None),
        });
        let registered_weak = Arc::downgrade(&registered);
        let transport: Arc<dyn ContentObserverTransport> =
            NativeContentObserverTransport::new_fallible_handler(
                allocate_content_observer_id(),
                HandlerExecutor::new(handler),
                Arc::new(move |change: ContentObserverChange| registered.on_change(change)),
            )?;
        // The callback owns RegisteredObserver strongly. The NMS field owns only these weak
        // callback edges; before observe it holds one bootstrap transport, with no outer Arc.
        Ok(Arc::new(Self {
            data,
            bootstrap_transport: Mutex::new(Some(transport.clone())),
            transport: Arc::downgrade(&transport),
            registered: registered_weak,
            registration_may_have_escaped: AtomicBool::new(false),
        }))
    }

    fn detach_bootstrap_transport(&self) {
        let bootstrap = self
            .bootstrap_transport
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        // Releasing the last transport reference can release its retained NMS outer. This is
        // deliberately outside the extra Rust mutex; the original Java monitor is not here.
        drop(bootstrap);
    }

    /// Eight `registerContentObserver(uri, false, this, USER_ALL)` calls in the original
    /// order, then synchronous `update(null)`. A failure keeps earlier registrations and this
    /// same observer identity; it does not finish the remaining calls or roll back the prefix.
    #[allow(clippy::result_large_err)]
    pub(in crate::notification_manager_service) fn observe(&self) -> Result<(), NotificationSettingsObserverError> {
        let resolver = self
            .data
            .context
            .content_resolver()
            .map_err(NotificationSettingsObserverError::Context)?;
        let service = native_framework::native_content_adapter::framework_content_service()
            // The Framework ContentResolver service lookup returns Binder Status, not a
            // ContentError from an observer registration. Preserve its original local
            // exception/transport cause before any observer state or registration is touched.
            .map_err(|status| NotificationSettingsObserverError::Effect(
                native_framework::native_binder_death::failure::status_to_callback_failure(status)))?;
        let transport = self.transport.upgrade().expect(
            "NMS retains an unregistered observer; ContentService retains a registered one",
        );
        let registered = self
            .registered
            .upgrade()
            .expect("same registered observer callback owner");
        let target_sdk = self
            .data
            .context
            .application_target_sdk()
            .map_err(NotificationSettingsObserverError::Context)?;
        for uri in self.data.uris.registration_order() {
            // Transport/queued Handler callbacks must retain the original inner-class outer.
            // This is installed before Binder can publish the first registration. A reported
            // failure cannot prove Binder did not accept the observer: the adapter retains its
            // entry on failure and can itself fail after a successful remote transaction.
            let outer = self
                .data
                .effects
                .upgrade()
                .expect("NMS retains SettingsObserver through phase 600");
            registered.retain_outer(outer);
            // The Java register overload returns void; a ContentService decision to ignore a
            // registration is not converted into a new NMS exception or a success placeholder.
            match resolver.register_retained_content_observer(
                &service,
                uri,
                false,
                transport.clone(),
                USER_ALL,
                target_sdk,
            ) {
                Ok(true) => {
                    if !self
                        .registration_may_have_escaped
                        .swap(true, Ordering::Relaxed)
                    {
                        self.detach_bootstrap_transport();
                    }
                }
                Ok(false) => {
                    if !self.registration_may_have_escaped.load(Ordering::Relaxed) {
                        registered.release_outer();
                    }
                }
                Err(error) => {
                    // `Err` is an uncertain commit, not a failed registration proof. Let the
                    // remote Binder/queued Handler keep the callback and outer alive if it was
                    // accepted; if neither retained it, both release naturally when the local
                    // transport/service references leave this frame. Do not synthesize an
                    // unregister or clear the outer before a possible queued onChange.
                    if !self
                        .registration_may_have_escaped
                        .swap(true, Ordering::Relaxed)
                    {
                        self.detach_bootstrap_transport();
                    }
                    return Err(NotificationSettingsObserverError::Content(error));
                }
            }
        }
        self.update(None)
            .map_err(NotificationSettingsObserverError::Effect)
    }

    /// Original public `update(uri)` is also called from the user-switch receiver with null.
    /// NMS invokes this on the original thread, independently of the Handler observer callback.
    pub(in crate::notification_manager_service) fn update(&self, uri: Option<&ContentUri>) -> Result<(), CallbackFailure> {
        let outer = self
            .data
            .effects
            .upgrade()
            .expect("NMS retains SettingsObserver during direct update");
        self.data.update(uri, outer.as_ref())
    }
}

impl ObserverData {
    fn update(
        &self,
        uri: Option<&ContentUri>,
        effects: &dyn SettingsObserverEffects,
    ) -> Result<(), CallbackFailure> {
        // Java evaluates getContext().getContentResolver() at the start even when uri matches
        // no branch. SettingsIntClient was injected from this exact retained resolver/holders.
        let _resolver = self.context.content_resolver().map_err(|message| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
        })?;
        let matches = |target: &ContentUri| uri.map_or(true, |changed| changed == target);

        if matches(&self.uris.pulse) {
            let enabled =
                self.settings
                    .system_for_user("notification_light_pulse", 0, USER_CURRENT)?
                    != 0;
            effects.apply_pulse_enabled(enabled)?;
        }
        if matches(&self.uris.rate) {
            let current = effects.current_max_enqueue_rate();
            let value = self
                .settings
                .global_float("max_notification_enqueue_rate", current)?;
            effects.set_max_enqueue_rate(value);
        }
        if matches(&self.uris.badging) {
            effects.update_badging()?;
        }
        if matches(&self.uris.bubbles) {
            effects.update_bubbles()?;
        }
        if matches(&self.uris.history) {
            for user_id in effects.current_profile_ids() {
                let enabled =
                    self.settings
                        .secure_for_user("notification_history_enabled", 0, user_id)?
                        == 1;
                effects.history_enabled(user_id, enabled)?;
            }
        }
        if matches(&self.uris.media) {
            effects.update_media()?;
        }
        if matches(&self.uris.lock_private) {
            effects.update_lockscreen_private()?;
        }
        if matches(&self.uris.lock_show) {
            effects.update_lockscreen_show()?;
        }
        Ok(())
    }
}
