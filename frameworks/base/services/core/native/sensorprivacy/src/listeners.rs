// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SensorPrivacyHandler's separate original listener lists and additional death refcounts.
use super::{SensorPrivacyService, Result, exception};
use binder::{ExceptionCode, SpIBinder};
use native_framework::native_binder_death::{BinderDeathRecipient, BinderFailure};
use native_monitor_client::Monitor;
use native_framework::native_remote_callback_list::RemoteCallbackList;
use std::{collections::BTreeMap, ffi::{c_void, c_char, CStr}, sync::{Arc, Mutex, MutexGuard}};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
fn broadcast_error(message: String) -> super::Failure {
    exception(ExceptionCode::ILLEGAL_STATE, "java.lang.IllegalStateException", &message).into()
}
struct Death { recipient: BinderDeathRecipient, references: i32 }
pub(super) struct Listeners {
    handler: native_framework::native_handler_runtime::Handler,
    monitor: Monitor,
    all: Arc<RemoteCallbackList>,
    toggles: Arc<RemoteCallbackList>,
    deaths: Mutex<BTreeMap<SpIBinder, Death>>,
}
impl Listeners {
    pub(super) fn new() -> std::io::Result<Self> {
        let handler = crate::native_fg_thread::FgThread::process_shared()?.queue().create_handler(false, false);
        Ok(Self { handler, monitor: Monitor::new(), all: RemoteCallbackList::new(),
            toggles: RemoteCallbackList::new(), deaths: Mutex::new(BTreeMap::new()) })
    }
    pub(super) fn handler(&self) -> native_framework::native_handler_runtime::Handler { self.handler.clone() }
    pub(super) fn add(&self, owner: &Arc<SensorPrivacyService>, listener: SpIBinder, toggle: bool) -> Result<()> {
        let _guard = self.monitor.enter();
        if !(if toggle { &self.toggles } else { &self.all }).register(listener.clone())? { return Ok(()); }
        {
            let mut deaths = lock(&self.deaths);
            if let Some(death) = deaths.get_mut(&listener) {
                death.references = death.references.wrapping_add(1);
                return Ok(());
            }
        }
        let weak = Arc::downgrade(owner);
        let callback = listener.clone();
        let recipient = BinderDeathRecipient::new(move |_| {
            if let Some(owner) = weak.upgrade() {
                // Original DeathRecipient removes only the all-sensors registration, through
                // the public permission-checked method, even if it was a toggle listener.
                owner.remove_sensor_privacy_listener(Some(&callback), false)?;
            }
            Ok(())
        });
        if let Err(error) = recipient.link(&listener) {
            if !error.is_remote_failure() { return Err(error.original_link_exception_status().into()); }
        }
        lock(&self.deaths).insert(listener, Death { recipient, references: 1 });
        Ok(())
    }
    pub(super) fn remove(&self, listener: &SpIBinder, toggle: bool) -> Result<()> {
        let _guard = self.monitor.enter();
        if !(if toggle { &self.toggles } else { &self.all }).unregister(listener)? { return Ok(()); }
        let removed = {
            let mut deaths = lock(&self.deaths);
            let Some(death) = deaths.get_mut(listener) else { return Ok(()); };
            death.references = death.references.wrapping_sub(1);
            if death.references == 0 { deaths.remove(listener) } else { None }
        };
        if let Some(death) = removed {
            // With both non-null handles, BinderProxy.unlinkToDeath maps all unlink errors
            // to NoSuchElementException (android_util_Binder.cpp:1526), caught here in Java.
            let _ = death.recipient.unlink(listener);
        }
        Ok(())
    }
    pub(super) fn notify_all(&self, enabled: bool) -> Result<()> {
        // No mListenerLock and no finally in the original all-sensors callback.
        let snapshot = self.all.begin_broadcast_explicit().map_err(broadcast_error)?;
        for listener in snapshot.callbacks() { notify(listener, -1, -1, enabled)?; }
        snapshot.finish().map_err(broadcast_error)
    }
    pub(super) fn notify_toggle(&self, toggle_type: i32, sensor: i32, enabled: bool) -> Result<()> {
        let _guard = self.monitor.enter();
        let result = (|| {
            let snapshot = self.toggles.begin_broadcast_explicit().map_err(broadcast_error)?;
            for listener in snapshot.callbacks() { notify(listener, toggle_type, sensor, enabled)?; }
            Ok(())
        })();
        // The Java try includes beginBroadcast itself. Its finally runs even if begin throws,
        // and a finish failure replaces the primary error, rather than being suppressed.
        self.toggles.finish_broadcast().map_err(broadcast_error)?;
        result
    }
}
fn notify(listener: &SpIBinder, toggle_type: i32, sensor: i32, enabled: bool) -> Result<()> {
    extern "C" {
        fn native_sensor_privacy_notify(target: *mut c_void, toggle_type: i32, sensor: i32,
            enabled: bool, context: *mut c_void,
            error: unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const c_char));
    }
    unsafe extern "C" fn error(context: *mut c_void, exception_code: i32, transaction_error: i32,
        service_specific_error: i32, message: *const c_char) {
        *context.cast::<Option<BinderFailure>>() = Some(BinderFailure { exception_code,
            transaction_error, service_specific_error,
            message: CStr::from_ptr(message).to_string_lossy().into_owned() });
    }
    let mut failure: Option<BinderFailure> = None;
    unsafe { native_sensor_privacy_notify(listener.as_raw().cast(), toggle_type, sensor, enabled,
        (&mut failure as *mut Option<BinderFailure>).cast(), error); }
    match failure {
        None => Ok(()),
        Some(error) if error.is_remote_aidl_exception() => {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "SensorPrivacyService",
                &format!("Caught an exception notifying listener {listener:?}: {error}"));
            Ok(())
        }
        Some(error) => Err(error.into()),
    }
}
