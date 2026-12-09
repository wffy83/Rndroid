// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! BlurController's distinct listener, lock and callback state. Service registrations occur in
//! `construct` only after the same PowerManager/Settings/Content owner APIs are available.

use binder::SpIBinder;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeSystemActivityThread, ReceiverCallbackError,
    ReceiverRegistrationSpec,
};
use native_framework::native_appops_framework_client::receiver_id_for_object;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentError, ContentObserverRegistration,
    NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPowerManager};
use native_framework::native_cross_window_blur_listeners::{cross_window_blur_supported, notify_enabled};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::IntentFilter;
use native_monitor_client::Monitor;
use native_framework::native_power_manager_client::OnThermalStatusChangedListener;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use native_framework::native_tunnel_mode_enabled_listener_client::TunnelModeEnabledListener;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

type AnyError = Box<dyn std::error::Error + Send + Sync>;
const THERMAL_STATUS_CRITICAL: i32 = 4;

struct PowerSaveReceiver {
    owner: Arc<BlurController>,
    power: Arc<NativeContextPowerManager>,
}

impl NativeBroadcastReceiver for PowerSaveReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some("android.os.action.POWER_SAVE_MODE_CHANGED") {
            return Ok(());
        }
        let enabled = self.power.is_power_save_mode()?;
        self.owner.set_power_save_mode(enabled)?;
        Ok(())
    }
}

struct ThermalListener {
    owner: Arc<BlurController>,
}

impl OnThermalStatusChangedListener for ThermalListener {
    fn on_thermal_status_changed(&self, status: i32) -> Result<(), CallbackFailure> {
        self.owner
            .set_critical_thermal_status(status >= THERMAL_STATUS_CRITICAL)
    }
}

#[derive(Default)]
struct Flags {
    in_power_save_mode: bool,
    critical_thermal_status: bool,
    blur_disabled_setting: bool,
    tunnel_mode_enabled: bool,
}

/// One WMS-owned BlurController, independent of WMS mGlobalLock as in API 34.
#[allow(dead_code)]
pub(in crate::window_manager) struct BlurController {
    context: Mutex<Option<NativeApplicationContext>>,
    listeners: Arc<RemoteCallbackList>,
    lock: Monitor,
    blur_enabled: AtomicBool,
    flags: Mutex<Flags>,
    tunnel_listener: Mutex<Option<Arc<TunnelModeEnabledListener>>>,
    content_registration: Mutex<Option<ContentObserverRegistration>>,
}

impl BlurController {
    /// Runs Java field initializers before assigning mContext. `nativeCreate` constructs the
    /// Binder endpoint now; registration happens later in the constructor body. This object is
    /// not complete or publishable until every real registration and initial query succeeds.
    pub(in crate::window_manager) fn allocate(context: NativeApplicationContext) -> Result<Arc<Self>, io::Error> {
        let owner = Arc::new(Self {
            context: Mutex::new(None),
            listeners: RemoteCallbackList::new(),
            lock: Monitor::new(),
            blur_enabled: AtomicBool::new(false),
            flags: Mutex::new(Flags::default()),
            tunnel_listener: Mutex::new(None),
            content_registration: Mutex::new(None),
        });
        let weak: Weak<Self> = Arc::downgrade(&owner);
        let tunnel_listener = Arc::new(TunnelModeEnabledListener::new(Arc::new(move |enabled| {
            let owner = weak.upgrade().ok_or_else(|| {
                CallbackFailure::new(io::Error::new(
                    io::ErrorKind::Other,
                    "BlurController released before tunnel callback",
                ))
            })?;
            owner.set_tunnel_mode_enabled(enabled)
        }))?);
        *owner
            .tunnel_listener
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tunnel_listener);
        *owner
            .context
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(context);
        Ok(owner)
    }

    /// API-34 constructor body: Context broadcast registration; first PowerManager query;
    /// ContentObserver(null) registration and Global read; thermal listener and status read;
    /// SF tunnel registration; final enabled-state computation. Successful registrations are
    /// retained before any later failure, as they are in Java's original owner tables.
    pub(in crate::window_manager) fn construct(
        context: NativeApplicationContext,
        power: Arc<NativeContextPowerManager>,
        activity_thread: &NativeSystemActivityThread,
        settings: NativeSettingsIntClient,
    ) -> Result<Arc<Self>, AnyError> {
        let owner = Self::allocate(context.clone())?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.net.conn.CONNECTIVITY_CHANGE");
        filter.add_action("android.os.action.POWER_SAVE_MODE_CHANGED");
        let receiver_object = NativeBroadcastReceiverObject::new(Box::new(PowerSaveReceiver {
            owner: Arc::clone(&owner),
            power: Arc::clone(&power),
        }));
        let receiver =
            activity_thread.broadcast_receiver_in_context(&context, &receiver_object, None)?;
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter,
            package_name: context.package_name(),
            feature_id: None,
            receiver_id: Some(receiver_id_for_object(
                "com.android.server.wm.BlurController$2",
                receiver_object.identity_hash_code(),
            )),
            required_permission: None,
            user_id: -1,
            flags: 0,
        })?;
        owner
            .flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .in_power_save_mode = power.is_power_save_mode()?;

        let resolver = context.content_resolver()?;
        if !settings.matches_resolver(&resolver) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "BlurController must use mContext's ContentResolver",
            )
            .into());
        }
        let uri = settings
            .window_manager_observers()
            .disable_window_blurs_uri()?;
        let callback_owner = Arc::clone(&owner);
        let callback_settings = settings.clone();
        let transport = NativeContentObserverTransport::new_fallible_direct(
            allocate_content_observer_id(),
            Arc::new(move |_change| {
                let disabled = callback_settings
                    .global("disable_window_blurs", 0)
                    .map_err(|error| ContentError::Operation(error.to_string()))?
                    == 1;
                callback_owner
                    .set_blur_disabled_setting(disabled)
                    .map_err(|error| ContentError::Operation(error.to_string()))
            }),
        )?;
        let service = native_framework::native_content_adapter::framework_content_service()?;
        let registration = resolver.register_content_observer(
            service,
            &uri,
            false,
            transport,
            i32::try_from(context.user_id())?,
            context.application_target_sdk()?,
        )?;
        *owner
            .content_registration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = registration;
        owner
            .flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .blur_disabled_setting = settings.global("disable_window_blurs", 0)? == 1;

        let thermal_listener: Arc<dyn OnThermalStatusChangedListener> = Arc::new(ThermalListener {
            owner: Arc::clone(&owner),
        });
        power.add_thermal_status_listener(thermal_listener)?;
        owner
            .flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .critical_thermal_status =
            power.get_current_thermal_status()? >= THERMAL_STATUS_CRITICAL;
        let tunnel = owner
            .tunnel_listener
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .cloned()
            .expect("BlurController field initializer nativeCreate");
        tunnel.register()?;
        owner.update_blur_enabled()?;
        Ok(owner)
    }

    fn set_tunnel_mode_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tunnel_mode_enabled = enabled;
        self.update_blur_enabled()
    }

    pub(in crate::window_manager) fn set_power_save_mode(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .in_power_save_mode = enabled;
        self.update_blur_enabled()
    }

    pub(in crate::window_manager) fn set_critical_thermal_status(
        &self,
        critical: bool,
    ) -> Result<(), CallbackFailure> {
        self.flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .critical_thermal_status = critical;
        self.update_blur_enabled()
    }

    pub(in crate::window_manager) fn set_blur_disabled_setting(&self, disabled: bool) -> Result<(), CallbackFailure> {
        self.flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .blur_disabled_setting = disabled;
        self.update_blur_enabled()
    }

    /// Java's `synchronized(mLock)` encompasses the volatile store and entire Binder broadcast.
    /// Only the short Rust data guard is released before calling listeners; the ART monitor is
    /// retained and reentrant if a local callback calls back into this BlurController.
    fn update_blur_enabled(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.lock.enter();
        let flags = self
            .flags
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let enabled = cross_window_blur_supported()
            && !flags.blur_disabled_setting
            && !flags.in_power_save_mode
            && !flags.tunnel_mode_enabled
            && !flags.critical_thermal_status;
        drop(flags);
        if self.blur_enabled.load(Ordering::SeqCst) == enabled {
            return Ok(());
        }
        self.blur_enabled.store(enabled, Ordering::SeqCst);
        let snapshot = self
            .listeners
            .begin_broadcast_explicit()
            .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))?;
        for listener in snapshot.callbacks().iter().rev() {
            match notify_enabled(listener, enabled) {
                Ok(()) => {}
                Err(error) if error.is_remote_transport_failure() => {}
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        snapshot
            .finish()
            .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::Other, error)))
    }

    #[allow(dead_code)] // Reached by the later IWindowManager Binder listener transaction.
    pub(in crate::window_manager) fn register_listener(
        self: &Arc<Self>,
        listener: Option<SpIBinder>,
    ) -> binder::Result<bool> {
        let Some(listener) = listener else { return Ok(false); };
        self.listeners.register(listener)?;
        Ok(self.get_blur_enabled())
    }

    #[allow(dead_code)] // Reached by the later IWindowManager Binder listener transaction.
    pub(in crate::window_manager) fn unregister_listener(&self, listener: Option<&SpIBinder>) -> binder::Result<()> {
        if let Some(listener) = listener {
            self.listeners.unregister(listener)?;
        }
        Ok(())
    }

    #[allow(dead_code)] // Queried by register_listener once its Binder consumer is connected.
    pub(in crate::window_manager) fn get_blur_enabled(&self) -> bool {
        self.blur_enabled.load(Ordering::SeqCst)
    }
}
