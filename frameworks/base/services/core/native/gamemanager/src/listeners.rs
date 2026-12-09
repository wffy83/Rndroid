// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GameManagerService's IGameModeListener registrations and original synchronous callback.

use binder::{binder_impl::FIRST_CALL_TRANSACTION, DeathRecipient, IBinder, SpIBinder, Status, StatusCode};
use native_framework::{native_binder_death::{self, proxy}, native_binder_failure_sdk::status_to_callback_failure,
    native_handler_runtime::CallbackFailure, native_log_output::{self as log, SYSTEM},
    native_monitor_client::Monitor};
use std::sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex, PoisonError};

const TAG: &str = "GameManagerService";

struct Listener {
    binder: SpIBinder,
    uid: i32,
    registration: u64,
    death: Option<DeathRecipient>,
}

/// The original listener map owns subscriptions until remove or death. The death
/// callback observes its allocation without creating a strong cycle back to it.
pub(super) struct ModeListeners {
    monitor: Monitor,
    next_registration: AtomicU64,
    listeners: Mutex<Vec<Listener>>,
}

impl ModeListeners {
    pub(super) fn new() -> Self {
        Self { monitor: Monitor::new(), next_registration: AtomicU64::new(0), listeners: Mutex::default() }
    }

    pub(super) fn add(self: &Arc<Self>, mut binder: SpIBinder, uid: i32) -> Result<(), CallbackFailure> {
        let retired = {
            let _monitor = self.monitor.enter();
            let registration = self.next_registration.fetch_add(1, Ordering::Relaxed);
            let death = if binder.is_remote() {
                let owner = Arc::downgrade(self);
                let mut recipient = DeathRecipient::new(move || {
                    if let Some(owner) = owner.upgrade() {
                        owner.remove_matching(|entry| entry.registration == registration);
                    }
                });
                if let Err(status) = binder.link_to_death(&mut recipient) {
                    if status == StatusCode::DEAD_OBJECT {
                        log::error(SYSTEM, TAG, &format!(
                            "Failed to link death recipient for IGameModeListener from caller {uid}, abandoned its listener registration"));
                        return Ok(());
                    }
                    return Err(status_to_callback_failure(Status::from(status)));
                }
                Some(recipient)
            } else { None };
            let mut listeners = self.listeners.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = Listener { binder, uid, registration, death };
            if let Some(previous) = listeners.iter_mut().find(|old| old.binder == entry.binder) {
                Some(std::mem::replace(previous, entry))
            } else {
                listeners.push(entry);
                None
            }
        };
        unlink(retired);
        Ok(())
    }

    pub(super) fn remove(&self, binder: &SpIBinder) {
        self.remove_matching(|entry| &entry.binder == binder);
    }

    pub(super) fn count(&self) -> i32 {
        let _monitor = self.monitor.enter();
        self.listeners.lock().unwrap_or_else(PoisonError::into_inner).len() as i32
    }

    fn remove_matching(&self, matches: impl FnMut(&Listener) -> bool) {
        let retired = {
            let _monitor = self.monitor.enter();
            let mut listeners = self.listeners.lock().unwrap_or_else(PoisonError::into_inner);
            listeners.iter().position(matches).map(|index| listeners.remove(index))
        };
        unlink(retired);
    }

    pub(super) fn notify(&self, package: &str, previous: i32, mode: i32, user: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let callbacks: Vec<_> = self.listeners.lock().unwrap_or_else(PoisonError::into_inner).iter()
            .map(|entry| (entry.binder.clone(), entry.uid)).collect();
        let descriptor: Vec<u16> = "android.app.IGameModeListener".encode_utf16().collect();
        let package = package.to_owned();
        for (listener, uid) in callbacks {
            let result = (|| {
                let reply = proxy::transact_with_descriptor(&listener, &descriptor, FIRST_CALL_TRANSACTION, 0, true,
                    |mut data| { data.write(&package)?; data.write(&previous)?; data.write(&mode)?; data.write(&user) })?;
                let Some(parcel) = reply.parcel.filter(|_| reply.handled) else {
                    return Err(Status::from(StatusCode::UNKNOWN_TRANSACTION));
                };
                proxy::read_exception(parcel.borrowed_ref())
            })();
            if let Err(error) = result {
                if !native_binder_death::is_remote_aidl_exception_status(&error) {
                    return Err(status_to_callback_failure(error));
                }
                log::warning(SYSTEM, TAG, &format!("Cannot notify game mode change for listener added by {uid}"));
            }
        }
        Ok(())
    }
}

fn unlink(retired: Option<Listener>) {
    if let Some(Listener { mut binder, death: Some(mut recipient), .. }) = retired {
        let _ = binder.unlink_to_death(&mut recipient);
    }
}
