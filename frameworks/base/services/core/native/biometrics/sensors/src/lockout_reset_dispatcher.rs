// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/biometrics/sensors/LockoutResetDispatcher.java
// Copyright (C) 2020 The Android Open Source Project

//! Original LockoutResetDispatcher registration, live list, death and two-second wake lock.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use native_framework::{native_context_impl::NativeApplicationContext,
    native_biometric_interfaces::lockout_reset_callback::IBiometricServiceLockoutResetCallback,
    native_binder_death::{self, BinderDeathRecipient},
    native_binder_failure_sdk::status_to_callback_failure,
    native_handler_runtime::CallbackFailure,
    native_log_output as log,
    native_power_manager_client::PowerWakeLock,
    native_remote_callback::{BnRemoteCallback, IRemoteCallback},
    native_throwable_sdk};
use std::sync::{Arc, Mutex, Weak};

const TAG: &str = "LockoutResetTracker";

struct ClientCallback {
    package: Option<Vec<u16>>,
    callback: Strong<dyn IBiometricServiceLockoutResetCallback>,
    wake: Arc<PowerWakeLock>,
}
impl ClientCallback {
    fn new(context: &NativeApplicationContext,
        callback: Strong<dyn IBiometricServiceLockoutResetCallback>, package: Option<&[u16]>)
        -> Result<Arc<Self>, CallbackFailure> {
        let power = context.power_manager().map_err(status_to_callback_failure)?;
        let package = package.map(<[u16]>::to_vec);
        let wake = power.ok_or_else(crate::native_biometric_sensors::null_pointer)?
            .new_wake_lock(1, "LockoutResetMonitor:SendLockoutReset")
            .map_err(status_to_callback_failure)?;
        Ok(Arc::new(Self { package, callback, wake: Arc::new(wake) }))
    }
    fn release_wake_lock(&self) -> Result<(), CallbackFailure> {
        if self.wake.is_held() { self.wake.release().map_err(status_to_callback_failure)?; }
        Ok(())
    }
    fn send_lockout_reset(self: &Arc<Self>, sensor: i32) -> Result<(), CallbackFailure> {
        let result = (|| {
            self.wake.acquire_with_timeout(2000).map_err(status_to_callback_failure)?;
            let server = BnRemoteCallback::new_binder(
                ServerCallback { client: Arc::clone(self) }, BinderFeatures::default());
            self.callback.on_lockout_reset(sensor, Some(server)).map_err(|failure| failure.original)
        })();
        match result {
            Ok(()) => Ok(()),
            Err(original) if native_binder_death::is_remote_callback_failure(&original) => {
                let readout = native_throwable_sdk::borrowed_readout(&original)
                    .ok_or_else(|| original.clone())?;
                unsafe { log::write_exception_utf16(log::SYSTEM, 5,
                    &TAG.to_utf16_vec(),
                    &"Failed to invoke onLockoutReset: ".to_utf16_vec(), readout) }
                    .map_err(log::LogPrintFailure::into_callback_failure)?;
                self.release_wake_lock()
            },
            Err(original) => Err(original),
        }
    }
}
struct ServerCallback { client: Arc<ClientCallback> }
impl Interface for ServerCallback {}
impl IRemoteCallback for ServerCallback {
    fn send_result(&self, _: Option<native_framework::native_bundle_object::BundleReference>) -> binder::Result<()> {
        self.client.release_wake_lock()
            .map_err(native_binder_death::failure::callback_failure_to_status)
    }
}
struct Clients { rows: Vec<Arc<ClientCallback>>, mod_count: i32 }

/// The same service-owned ArrayList and one original DeathRecipient.
/// Rust bookkeeping guards do not add a monitor around Java's unsynchronized methods.
pub struct LockoutResetDispatcher {
    context: Arc<NativeApplicationContext>,
    clients: Mutex<Clients>,
    death: BinderDeathRecipient,
}
impl LockoutResetDispatcher {
    /// Original constructor initializes the list; it does not look up PowerManager.
    pub fn new(context: Arc<NativeApplicationContext>) -> Arc<Self> {
        Arc::new_cyclic(|weak: &Weak<Self>| {
            let target = weak.clone();
            let death = BinderDeathRecipient::new_fallible(move |who| {
                // No dispatcher -> Binder -> death holder -> dispatcher strong ring.
                // Accepted delivery retains this SAME dispatcher until report/return.
                let Some(target) = target.upgrade() else { return Ok(()); };
                target.binder_died(who.as_ref())
            });
            Self { context, clients: Mutex::new(Clients { rows: Vec::new(), mod_count: 0 }), death }
        })
    }
    /// Original null log, constructor -> append -> link. No rollback on a failed link.
    pub fn add_callback(&self, callback: Option<Strong<dyn IBiometricServiceLockoutResetCallback>>,
        package: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let Some(callback) = callback else {
            let mut message = "Callback from : ".to_utf16_vec();
            message.extend_from_slice(package.unwrap_or(&[110, 117, 108, 108]));
            message.extend(" is null".encode_utf16());
            log::warning_nullable(3, Some(&TAG.to_utf16_vec()), Some(&message))?;
            return Ok(());
        };
        let client = ClientCallback::new(&self.context, callback, package)?;
        {
            let mut clients = self.clients.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            clients.rows.push(Arc::clone(&client));
            clients.mod_count = clients.mod_count.wrapping_add(1);
        }
        if let Err(error) = self.death.link(&client.callback.as_binder()) {
            let original = status_to_callback_failure(error.original_link_exception_status());
            if error.is_remote_failure() { crate::native_biometric_sensors::log_remote(TAG, "Failed to link to death", &original)?; }
            else { return Err(original); }
        }
        Ok(())
    }
    fn next(&self, cursor: usize, expected: i32)
        -> Result<Option<Arc<ClientCallback>>, CallbackFailure> {
        let clients = self.clients.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // ArrayList.Itr.hasNext compares cursor and size BEFORE next's modCount check.
        if cursor == clients.rows.len() { return Ok(None); }
        if clients.mod_count != expected {
            drop(clients);
            return Err(native_throwable_sdk::concurrent_modification_failure());
        }
        Ok(clients.rows.get(cursor).cloned())
    }
    fn binder_died(&self, who: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let text = match who {
            None => "null".to_utf16_vec(),
            Some(who) => native_binder_death::binder_proxy_object_to_string_utf16(who)
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "Local Binder obituary diagnostic is not paired")))?,
        };
        let mut message = "Callback binder died: ".to_utf16_vec();
        message.extend_from_slice(&text);
        log::error_nullable(3, Some(&TAG.to_utf16_vec()), Some(&message))?;
        let mut expected = self.clients.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count;
        let mut cursor = 0;
        while let Some(client) = self.next(cursor, expected)? {
            if who.map_or(false, |who| *who == client.callback.as_binder()) {
                let mut message = "Removing dead callback for: ".to_utf16_vec();
                message.extend_from_slice(client.package.as_deref().unwrap_or(&[110, 117, 108, 108]));
                log::error_nullable(3, Some(&TAG.to_utf16_vec()), Some(&message))?;
                client.release_wake_lock()?;
                let removed = {
                    let mut clients = self.clients.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if clients.mod_count != expected {
                        drop(clients);
                        return Err(native_throwable_sdk::concurrent_modification_failure());
                    }
                    let removed = clients.rows.remove(cursor);
                    clients.mod_count = clients.mod_count.wrapping_add(1);
                    expected = clients.mod_count; // ArrayList.Itr.remove updates expectedModCount.
                    removed
                };
                drop(removed); // Foreign/Binder/wake destruction never runs under the list guard.
            } else { cursor += 1; }
        }
        Ok(())
    }
    /// Original live fail-fast traversal, not a registration snapshot or fake empty list.
    pub fn notify_lockout_reset_callbacks(&self, sensor: i32) -> Result<(), CallbackFailure> {
        let expected = self.clients.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mod_count;
        let mut cursor = 0;
        while let Some(callback) = self.next(cursor, expected)? {
            cursor += 1;
            callback.send_lockout_reset(sensor)?;
        }
        Ok(())
    }
}
