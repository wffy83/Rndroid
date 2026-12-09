// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original android.os.CancellationSignal and its original Binder transport.
//! No execution thread, cancellation registry or separate signal state is added.
pub mod interface;
use interface::Interface;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::{Guard, Monitor, WaitError};
use std::sync::{Arc, Mutex, MutexGuard};

/// Original listener, called synchronously on the caller of cancel/setListener.
/// A shared signal can be canceled by any thread, including a Binder thread;
/// its listener must make its own captured state safe for those original calls.
/// Capture the signal weakly, or explicitly remove the registration before its
/// owner retires; Native ownership does not collect arbitrary callback cycles.
pub trait OnCancelListener: Send + Sync {
    /// Original onCancel; its original Throwable escapes after cancel's finally.
    fn on_cancel(&self) -> Result<(), CallbackFailure>;
}
struct Fields {
    canceled: bool,
    listener: Option<Arc<dyn OnCancelListener>>,
    remote: Option<Interface>,
    cancel_in_progress: bool,
}
/// Same original cancellation object and instance monitor.
///
/// | Field | Target / relationship / purpose / retirement |
/// |---|---|
/// | monitor | shared native monitor / owned / same wait/notify and synchronization / last signal |
/// | fields.listener | actual listener / registration / synchronous cancellation callback / replace/remove or last signal |
/// | fields.remote | actual ICancellationSignal object / owned member / forward cancellation / replace/remove or last signal |
///
/// Selected listener/remote snapshots remain owned through finally, then retire
/// outside both data and original monitor locks. Callers retain their original
/// owners and use weak inward captures; no Java GC cycle collection is added.
/// Listener capture or remote-forwarding cycles require explicit listener/remote
/// removal before owner retirement. No nonnull Native consumer exists yet;
/// future operation owners must preserve their original detach/finally points.
pub struct CancellationSignal {
    monitor: Monitor,
    fields: Mutex<Fields>,
}
impl CancellationSignal {
    /// Original constructor: both flags false and both nullable references null.
    pub fn new() -> Self {
        Self {
            monitor: Monitor::new(),
            fields: Mutex::new(Fields {
                canceled: false,
                listener: None,
                remote: None,
                cancel_in_progress: false,
            }),
        }
    }
    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original synchronized isCanceled.
    pub fn is_canceled(&self) -> bool {
        let _monitor = self.monitor.enter();
        let canceled = self.fields().canceled;
        canceled
    }
    /// Original isCanceled call, then the original OperationCanceledException.
    pub fn throw_if_canceled(&self) -> Result<(), CallbackFailure> {
        if self.is_canceled() {
            Err(crate::native_os_exceptions::operation_canceled_exception::OperationCanceledException::new()?.into_failure())
        } else {
            Ok(())
        }
    }
    /// Original flag publication, listener then remote calls, RemoteException
    /// catch only around the remote call, and unconditional monitor finally.
    pub fn cancel(&self) -> Result<(), CallbackFailure> {
        let (listener, remote) = {
            let _monitor = self.monitor.enter();
            let mut fields = self.fields();
            if fields.canceled {
                return Ok(());
            }
            fields.canceled = true;
            fields.cancel_in_progress = true;
            (fields.listener.clone(), fields.remote.clone())
        };
        let finished = FinishCancel(self);
        let result = (|| {
            if let Some(listener) = &listener {
                listener.on_cancel()?;
            }
            if let Some(remote) = &remote {
                cancel_remote(remote)?;
            }
            Ok(())
        })();
        drop(finished);
        drop(remote);
        drop(listener);
        result
    }
    /// Original listener reference comparison/replacement and already-canceled
    /// synchronous callback. Removed ownership retires after unlocking.
    pub fn set_on_cancel_listener(
        &self,
        listener: Option<Arc<dyn OnCancelListener>>,
    ) -> Result<(), CallbackFailure> {
        let (call, retired) = {
            let monitor = self.monitor.enter();
            self.wait_for_cancel_finished_locked(&monitor);
            let mut fields = self.fields();
            let same = match (&fields.listener, &listener) {
                (None, None) => true,
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                _ => false,
            };
            if same {
                return Ok(());
            }
            let retired = std::mem::replace(&mut fields.listener, listener.clone());
            (fields.canceled && listener.is_some(), retired)
        };
        drop(retired);
        if call {
            listener.as_ref().unwrap().on_cancel()?;
        }
        Ok(())
    }
    /// Original setRemote compares interface OBJECT identity, not IBinder
    /// equality. Only the original RemoteException catch suppresses a failure.
    pub fn set_remote(&self, remote: Option<Interface>) -> Result<(), CallbackFailure> {
        let (call, retired) = {
            let monitor = self.monitor.enter();
            self.wait_for_cancel_finished_locked(&monitor);
            let mut fields = self.fields();
            let same = match (&fields.remote, &remote) {
                (None, None) => true,
                (Some(old), Some(new)) => old.same_object(new),
                _ => false,
            };
            if same {
                return Ok(());
            }
            let retired = std::mem::replace(&mut fields.remote, remote.clone());
            (fields.canceled && remote.is_some(), retired)
        };
        drop(retired);
        if call {
            cancel_remote(remote.as_ref().unwrap())?;
        }
        Ok(())
    }
    fn wait_for_cancel_finished_locked(&self, monitor: &Guard<'_>) {
        loop {
            let in_progress = self.fields().cancel_in_progress;
            if !in_progress {
                break;
            }
            match monitor.wait(0, 0) {
                Ok(()) | Err(WaitError::Interrupted) => {}
                Err(WaitError::InvalidTimeout) => {
                    unreachable!("original Object.wait() uses zero timeout")
                }
            }
        }
    }
    /// Original private Transport constructor, with its one fresh signal.
    pub fn create_transport() -> Interface {
        interface::create_transport()
    }
    /// Returns only a locally constructed original private Transport's signal.
    /// Another ICancellationSignal implementation or a remote proxy yields null.
    pub fn from_transport(transport: Option<&Interface>) -> Option<Arc<Self>> {
        transport.and_then(Interface::transport_signal)
    }
}
impl Default for CancellationSignal {
    fn default() -> Self {
        Self::new()
    }
}
/// Same signal / synchronous borrow / original finally / end of this cancel call.
struct FinishCancel<'a>(&'a CancellationSignal);
impl Drop for FinishCancel<'_> {
    fn drop(&mut self) {
        let monitor = self.0.monitor.enter();
        self.0.fields().cancel_in_progress = false;
        monitor.notify_all();
    }
}
fn cancel_remote(remote: &Interface) -> Result<(), CallbackFailure> {
    match remote.cancel() {
        Ok(()) => Ok(()),
        Err(error) if error.remote_exception => Ok(()),
        Err(error) => Err(error.failure),
    }
}
