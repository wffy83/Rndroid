// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/SingleInstanceRemoteListener.java
// Copyright (C) 2021 The Android Open Source Project

//! Shell's SingleInstanceRemoteListener and its original executor/death boundary.
use crate::handler_executor::{HandlerExecutor, Runnable};
use binder::SpIBinder;
use native_binder_death::BinderDeathRecipient;
use native_binder_failure_sdk::{status_to_callback_failure, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const TAG: &str = "SingleInstanceRemoteListener";

/// One remote Binder registration for one external Shell interface.
pub(crate) struct SingleInstanceRemoteListener {
    listener: Mutex<Option<SpIBinder>>,
    death: BinderDeathRecipient,
}

impl SingleInstanceRemoteListener {
    pub(crate) fn new(executor: Arc<HandlerExecutor>,
        on_dead: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Arc<Self> {
        let on_dead = Arc::new(on_dead);
        Arc::new_cyclic(|same: &std::sync::Weak<Self>| {
            let same = same.clone();
            Self { listener: Mutex::new(None), death: BinderDeathRecipient::new_fallible(move |dead| {
                let (Some(listener), Some(dead)) = (same.upgrade(), dead) else { return Ok(()); };
                let on_dead = on_dead.clone();
                executor.execute(Runnable::new(move || {
                    if listener.clear_dead(&dead) {
                        on_dead()?;
                    }
                    Ok(())
                }))
            }) }
        })
    }

    fn listener(&self) -> MutexGuard<'_, Option<SpIBinder>> {
        self.listener.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns true when the controller should install its same forwarding callback.
    pub(crate) fn register<T: Send + Sync + 'static>(&self, remote: Option<&SpIBinder>,
        root: impl FnOnce() -> Result<Arc<T>, CallbackFailure>) -> Result<bool, CallbackFailure> {
        let mut registered = self.listener();
        self.unlink(registered.as_ref())?;
        if let Some(remote) = remote {
            let root = root()?;
            if let Err(error) = self.death.link_rooted(remote, &root) {
                if error.is_remote_failure() {
                    log_error("Failed to link to death")?;
                    return Ok(false);
                }
                return Err(status_to_callback_failure(error.original_link_exception_status()));
            }
        }
        let retired = std::mem::replace(&mut *registered, remote.cloned());
        drop(registered);
        drop(retired);
        Ok(true)
    }

    fn unlink(&self, listener: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        if let Some(listener) = listener {
            self.death.unlink(listener)
                .map_err(|error| status_to_callback_failure(error.unlink_exception_status()))?;
        }
        Ok(())
    }

    pub(crate) fn unregister(&self) -> Result<(), CallbackFailure> {
        let mut registered = self.listener();
        self.unlink(registered.as_ref())?;
        let retired = registered.take();
        drop(registered);
        drop(retired);
        Ok(())
    }

    fn clear_dead(&self, dead: &SpIBinder) -> bool {
        let mut registered = self.listener();
        if registered.as_ref() != Some(dead) { return false; }
        let retired = registered.take();
        drop(registered);
        drop(retired);
        true
    }

    pub(crate) fn call(&self, callback: impl FnOnce(&SpIBinder) -> Result<(), BinderTransactionFailure>)
        -> Result<(), CallbackFailure> {
        let listener = self.listener().clone();
        let Some(listener) = listener else {
            return log_error("Failed remote call on null listener");
        };
        match callback(&listener) {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception => {
                let readout = native_throwable_sdk::borrowed_readout(&error.failure)
                    .ok_or_else(|| error.failure.clone())?;
                let tag: Vec<_> = TAG.encode_utf16().collect();
                let text: Vec<_> = "Failed remote call".encode_utf16().collect();
                unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM,
                    6, &tag, &text, readout) }.map(|_| ())
            }
            Err(error) => Err(error.failure),
        }
    }
}

fn log_error(message: &str) -> Result<(), CallbackFailure> {
    let tag: Vec<_> = TAG.encode_utf16().collect();
    let message: Vec<_> = message.encode_utf16().collect();
    native_log_output::error_nullable(native_log_output::SYSTEM, Some(&tag), Some(&message)).map(|_| ())
}
