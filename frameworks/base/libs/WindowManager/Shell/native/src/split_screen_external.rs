// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shell Controller's replaceable ISplitScreen Binder.
use crate::{
    handler_executor::Runnable,
    shell_controller::ExternalInterfaceBinder,
    single_instance_remote_listener::SingleInstanceRemoteListener,
    split_screen_controller::SplitScreenController,
    stage_coordinator::SplitStageListener,
};
use binder::{binder_impl::BorrowedParcel, BinderFeatures, SpIBinder, StatusCode, WpIBinder};
use native_application_abi::SharedReference;
use native_binder_constructor_sdk::{new_attached_rooted, BinderImplementation, TransactionMetadata};
use native_binder_failure_sdk::{enforce_no_data_avail, status_to_callback_failure};
use native_handler_runtime::CallbackFailure;
use native_shell_split_screen_wire::{self as wire, StageEvent};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

const REGISTER: &str = "registerSplitScreenListener";
const UNREGISTER: &str = "unregisterSplitScreenListener";
const METHODS: [TransactionMetadata; 2] = [
    TransactionMetadata {
        code: wire::REGISTER,
        method_name: REGISTER,
        trace_name: "AIDL::java::ISplitScreen::registerSplitScreenListener::server",
    },
    TransactionMetadata {
        code: wire::UNREGISTER,
        method_name: UNREGISTER,
        trace_name: "AIDL::java::ISplitScreen::unregisterSplitScreenListener::server",
    },
];

pub(crate) struct SplitScreenExternal {
    controller: Mutex<Option<Arc<SplitScreenController>>>,
    listener: Arc<SingleInstanceRemoteListener>,
    forwarder: Arc<dyn SplitStageListener>,
    peer: Mutex<Option<WpIBinder>>,
    same: Weak<Self>,
}

struct Forwarder(Weak<SplitScreenExternal>);

impl SplitStageListener for Forwarder {
    fn on_event(&self, event: StageEvent) -> Result<(), CallbackFailure> {
        if let Some(receiver) = self.0.upgrade() {
            receiver.listener.call(|listener| event.send(listener))?;
        }
        Ok(())
    }
}

struct Registration {
    _receiver: Arc<SplitScreenExternal>,
    _application: SharedReference,
}

impl SplitScreenExternal {
    pub(crate) fn new(controller: Arc<SplitScreenController>) -> Arc<Self> {
        Arc::new_cyclic(|same: &Weak<Self>| {
            let enclosing = same.clone();
            let listener = SingleInstanceRemoteListener::new(controller.executor().clone(), move || {
                if let Some(receiver) = enclosing.upgrade() {
                    if let Some(controller) = lock(&receiver.controller).clone() {
                        controller.stage()?.unregister_remote_listener(&receiver.forwarder);
                    }
                }
                Ok(())
            });
            Self {
                controller: Mutex::new(Some(controller)),
                listener,
                forwarder: Arc::new(Forwarder(same.clone())),
                peer: Mutex::new(None),
                same: same.clone(),
            }
        })
    }

    fn post_update(self: &Arc<Self>, register: bool, remote: Option<SpIBinder>)
        -> Result<(), CallbackFailure> {
        let Some(controller) = lock(&self.controller).clone() else { return Ok(()); };
        controller.enforce_remote_call(if register { REGISTER } else { UNREGISTER })?;
        let receiver = self.clone();
        controller.executor().execute(Runnable::new(move || {
            let Some(controller) = lock(&receiver.controller).clone() else { return Ok(()); };
            let stage = controller.stage()?;
            if register {
                if receiver.listener.register(remote.as_ref(), || {
                    Ok(Arc::new(Registration {
                        _receiver: receiver.clone(),
                        _application: unsafe { SharedReference::from_owned(controller.rooted()?) },
                    }))
                })? {
                    stage.register_remote_listener(receiver.forwarder.clone())?;
                }
            } else {
                receiver.listener.unregister()?;
                stage.unregister_remote_listener(&receiver.forwarder);
            }
            Ok(())
        }))
    }
}

impl ExternalInterfaceBinder for SplitScreenExternal {
    fn invalidate(&self) -> Result<(), CallbackFailure> {
        let controller = lock(&self.controller).take();
        self.listener.unregister()?;
        if let Some(controller) = controller {
            controller.stage()?.unregister_remote_listener(&self.forwarder);
        }
        Ok(())
    }

    fn as_binder(&self) -> Result<SpIBinder, CallbackFailure> {
        let mut peer = lock(&self.peer);
        if let Some(active) = peer.as_ref().and_then(WpIBinder::promote) {
            return Ok(active);
        }
        let controller = lock(&self.controller).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let body = BinderBody(self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        let mut binder = new_attached_rooted(body, BinderFeatures::default(), &controller.rooted()?,
            wire::DESCRIPTOR, "com.android.wm.shell.splitscreen.SplitScreenController$ISplitScreenImpl",
            &METHODS)?;
        *peer = Some(binder.downgrade());
        Ok(binder)
    }
}

struct BinderBody(Arc<SplitScreenExternal>);

impl BinderImplementation for BinderBody {
    fn on_transact(&self, code: u32, input: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> Result<Result<(), StatusCode>, CallbackFailure> {
        if !matches!(code, wire::REGISTER | wire::UNREGISTER) {
            return Ok(Err(StatusCode::UNKNOWN_TRANSACTION));
        }
        let listener = input.read::<Option<SpIBinder>>()
            .map_err(|status| status_to_callback_failure(status.into()))?;
        enforce_no_data_avail(input)?;
        self.0.post_update(code == wire::REGISTER, listener)?;
        Ok(Ok(()))
    }
}

fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(PoisonError::into_inner)
}
