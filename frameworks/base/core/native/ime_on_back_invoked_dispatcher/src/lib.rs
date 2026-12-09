// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/ImeOnBackInvokedDispatcher.java
// Copyright (C) 2022 The Android Open Source Project

//! Original ImeOnBackInvokedDispatcher member construction and app-side receive.
//! Callback registration stays on the actual receiving Window dispatcher. This
//! class neither substitutes a ViewRoot nor owns another back-dispatch stack.

#[cfg(not(native_framework_libcore))]
extern crate self as native_ime_on_back_invoked_dispatcher;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_framework_binder_dispatch_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_result_receiver;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_result_receiver::{LocalResultReceiver, ReceiverBinding, RootedReceiver};
use std::sync::{Arc, Mutex, Weak};

/// Declaration-only same Root getter, shared with the actual IMM facet to
/// avoid importing the concrete Root/View owner back into this dispatcher.
pub trait RootDispatcher: Send + Sync {
    /// # Safety
    /// Run on the original IMM/Root main owner. Retain the same complete roots,
    /// dispatcher and callback/component/code sources through virtual calls,
    /// registration changes and failure release; field guards do not cover callbacks.
    unsafe fn on_back_invoked_dispatcher(&self) -> Result<Option<Arc<dyn WindowDispatcher>>, CallbackFailure>;
}

/// Same android.window Binder interface used by the retained callback-info value.
pub use forwarded_callback::{interface_from_binder, BnOnBackInvokedCallback, IOnBackInvokedCallback};

/// Original IMM override of getReceivingDispatcher. Its concrete owner is the
/// same IMM; an escaping result/Runnable promotes and keeps the whole owner.
pub trait ReceivingDispatcher: Send + Sync + 'static {
    /// This class-owned ResultReceiver's original mReceiver strong member root.
    /// Retention is part of the same IMM class allocation's native envelope,
    /// never a second Binder cache/registry or eagerly constructed Binder.
    fn retain_result_receiver_member(&self, receiver: binder::SpIBinder);
    /// Reads the actual current ViewRoot's WindowOnBackInvokedDispatcher.
    /// # Safety
    /// Caller is on the receiver's published original queue and roots it.
    unsafe fn receiving_dispatcher(&self)
        -> Result<Option<Arc<dyn WindowDispatcher>>, CallbackFailure>;
}

/// Original WindowOnBackInvokedDispatcher receiving methods. There is no
/// default implementation: the real ViewRoot must publish its actual object.
pub trait WindowDispatcher: Send + Sync + 'static {
    /// Original unchecked registration, using this same received callback.
    fn register_received_callback(&self, callback: Arc<ImeCallback>, priority: i32)
        -> Result<(), CallbackFailure>;
    /// Original unregister, with the same callback object that was registered.
    fn unregister_received_callback(&self, callback: &Arc<ImeCallback>)
        -> Result<(), CallbackFailure>;
}

/// The same remote/local IOnBackInvokedCallback. The actual Stub.asInterface
/// producer supplies it; its invocation does not pass through an APP Rust ABI.
pub trait ForwardedCallback: Send + Sync + 'static {
    /// Original onBackInvoked, preserving the full Binder/owned failure.
    fn on_back_invoked(&self) -> Result<(), CallbackFailure>;
}

/// Original ImeOnBackInvokedCallback fields, retained by both this ArrayList
/// and the actual receiving Window dispatcher.
pub struct ImeCallback {
    callback: Option<Arc<dyn ForwardedCallback>>,
    id: i32,
    priority: i32,
}
impl ImeCallback {
    /// Original immutable callback id used by unregisterReceivedCallback.
    pub fn id(&self) -> i32 { self.id }
    /// Original immutable priority, not a Window-dispatcher policy copy.
    pub fn priority(&self) -> i32 { self.priority }
    /// Invokes a present original Binder callback; only RemoteException is
    /// caught for the original Log.e, never another callback failure class.
    pub fn on_back_invoked(&self) -> Result<(), CallbackFailure> {
        let Some(callback) = &self.callback else { return Ok(()); };
        match callback.on_back_invoked() {
            Ok(()) => Ok(()),
            Err(failure) if native_binder_death::is_remote_callback_failure(&failure) => {
                let original = native_throwable_sdk::borrowed_readout(&failure)
                    .expect("positive original RemoteException readout");
                // Log.printlns uses the original shared Throwable printer;
                // the borrowed cause remains rooted by failure through return.
                let result = unsafe { crate::native_log_output::write_exception_utf16(
                    crate::native_log_output::MAIN, 6,
                    &"ImeBackDispatcher".to_utf16_vec(),
                    &"Exception when invoking forwarded callback. e: ".to_utf16_vec(),
                    original) };
                result.map(|_| ()).map_err(|failure|
                    crate::native_log_wtf::LogPrintFailure::from(failure).into_callback_failure())
            }
            Err(failure) => Err(failure),
        }
    }
}

struct State {
    callbacks: Mutex<Vec<Arc<ImeCallback>>>,
}
struct InwardReceiver {
    owner: Weak<dyn ReceivingDispatcher>,
    state: Arc<State>,
}
struct RootedImeReceiver {
    owner: Arc<dyn ReceivingDispatcher>,
    state: Arc<State>,
}
impl ReceiverBinding for InwardReceiver {
    fn rooted(&self) -> Arc<dyn RootedReceiver> {
        Arc::new(RootedImeReceiver {
            owner: self.owner.upgrade().expect("live original ImeDispatcher owner"),
            state: Arc::clone(&self.state),
        })
    }
}
impl RootedReceiver for RootedImeReceiver {
    fn on_receive_result(&self, code: i32, data: Option<crate::native_bundle::Bundle>)
        -> Result<(), CallbackFailure> {
        // The virtual getter precedes Bundle dereference, including unknown
        // codes. No callback-list guard crosses this original virtual call.
        let dispatcher = unsafe { self.owner.receiving_dispatcher()? };
        let Some(dispatcher) = dispatcher else { return Ok(()); };
        let data = data.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(&
            "Attempt to invoke virtual method 'int android.os.BaseBundle.getInt(java.lang.String)' on a null object reference"
                .to_utf16_vec())))?;
        let id = data.get_int("id", 0)?;
        if code == 0 {
            let priority = data.get_int("priority", 0)?;
            let callback = data.get_binder("callback")?.map(forwarded_callback::from_binder)
                .transpose()?;
            let callback = Arc::new(ImeCallback { callback, id, priority });
            self.state.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(Arc::clone(&callback));
            // Original ArrayList commit precedes registration and is not
            // undone when the receiving dispatcher throws.
            dispatcher.register_received_callback(callback, priority)?;
        } else if code == 1 {
            let callback = self.state.callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().find(|callback| callback.id == id).cloned();
            let Some(callback) = callback else {
                let _ = crate::native_log_output::error_record(crate::native_log_output::MAIN, "ImeBackDispatcher",
                    &format!("Ime callback not found. Ignoring unregisterReceivedCallback. callbackId: {id}"));
                return Ok(());
            };
            dispatcher.unregister_received_callback(&callback)?;
            let removed = {
                let mut callbacks = self.state.callbacks.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                callbacks.iter().position(|candidate| Arc::ptr_eq(candidate, &callback))
                    .map(|index| callbacks.remove(index))
            };
            drop(removed);
        }
        Ok(())
    }
}

mod forwarded_callback;

/// The original local ImeDispatcher member, with its own ArrayList and original
/// ResultReceiver. Serialization and the IME-side callback-wrapper producer are
/// not implemented by this selected local constructor/receiving half.
pub struct ImeOnBackInvokedDispatcher {
    result_receiver: Option<LocalResultReceiver>,
    remote_result_receiver: Option<binder::Strong<dyn crate::native_result_receiver::IResultReceiver>>,
    result_receiver_present: bool,
    state: Arc<State>,
    owner: Option<Weak<dyn ReceivingDispatcher>>,
}
impl ImeOnBackInvokedDispatcher {
    /// Creates the original local ResultReceiver with the supplied main Handler.
    pub fn new(handler: Handler, owner: Weak<dyn ReceivingDispatcher>) -> Self {
        let state = Arc::new(State { callbacks: Mutex::new(Vec::new()) });
        let binding = Arc::new(InwardReceiver { owner: owner.clone(), state: Arc::clone(&state) });
        Self { result_receiver: Some(LocalResultReceiver::new(Some(handler), binding)),
            remote_result_receiver: None, result_receiver_present: true, state, owner: Some(owner) }
    }
    /// Original IME-side unregisterOnBackInvokedCallback: RESULT_CODE_UNREGISTER with the
    /// callback's hashCode under RESULT_KEY_ID. The receiving app ignores unknown ids.
    pub fn unregister_on_back_invoked_callback(&self, callback_hash: i32) -> Result<(), CallbackFailure> {
        let bundle = crate::native_bundle::Bundle::from_original_typed_entries(&[crate::native_bundle::BundleWriteEntry {
            key: "id", value: crate::native_bundle::BundleWriteValue::Integer(callback_hash) }])?;
        self.send_result(1, Some(bundle))
    }
    /// Same local result-receiver call, preserving nullable resultData.
    pub fn send_result(&self, code: i32, data: Option<crate::native_bundle::Bundle>)
        -> Result<(), CallbackFailure> {
        if let Some(receiver) = &self.result_receiver { return receiver.send(code, data); }
        if let Some(receiver) = &self.remote_result_receiver {
            match receiver.send(code, data) {
                Err(failure) if native_binder_death::is_remote_callback_failure(&failure) => return Ok(()),
                result => return result,
            }
        }
        Ok(())
    }
    /// Original Parcelable writes its typed ResultReceiver, whose Binder is
    /// first constructed at this exact write rather than IMM construction.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, _flags: i32)
        -> Result<(), CallbackFailure> {
        native_binder_death::proxy::write_int(parcel, i32::from(self.result_receiver_present))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        if !self.result_receiver_present { return Ok(()); }
        if let Some(receiver) = &self.result_receiver {
            receiver.with_parcel_binder(|binder| {
                let owner = self.owner.as_ref().expect("local ImeDispatcher owner").upgrade()
                    .expect("actual Parcel writer retains this same IMM");
                owner.retain_result_receiver_member(binder.clone());
                native_binder_death::proxy::write_strong_binder(parcel, Some(&binder))
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            })
        } else {
            let binder = self.remote_result_receiver.as_ref().map(|receiver| receiver.as_binder());
            native_binder_death::proxy::write_strong_binder(parcel, binder.as_ref())
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        }
    }
    /// Reads the original typed ResultReceiver and retains its same Binder interface.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let result_receiver_present = native_binder_death::proxy::read_int(parcel) != 0;
        let remote_result_receiver = if result_receiver_present {
            native_binder_death::proxy::read_strong_binder(parcel)
                .map(crate::native_result_receiver::result_interface_from_binder).transpose()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?
        } else { None };
        Ok(Arc::new(Self { result_receiver: None, remote_result_receiver, result_receiver_present,
            state: Arc::new(State { callbacks: Mutex::new(Vec::new()) }), owner: None }))
    }
    /// Original live ArrayList iterator. Root getters are performed separately
    /// for each callback; no storage guard spans registration/unregistration.
    /// # Safety
    /// Run on the original IMM/Root main owner. Retain the same complete roots,
    /// dispatcher and callback/component/code sources through virtual calls,
    /// registration changes and failure release; field guards do not cover callbacks.
    pub unsafe fn switch_root_view<R: RootDispatcher + ?Sized>(&self,
        previous: Option<&R>, current: Option<&R>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let callback = {
                let callbacks = self.state.callbacks.lock().unwrap_or_else(|e| e.into_inner());
                if index >= callbacks.len() { break; }
                callbacks[index].clone()
            };
            if let Some(root) = previous {
                root.on_back_invoked_dispatcher()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .unregister_received_callback(&callback)?;
            }
            if let Some(root) = current {
                root.on_back_invoked_dispatcher()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .register_received_callback(callback.clone(), callback.priority)?;
            }
            index += 1;
        }
        Ok(())
    }

    /// Original clear's repeated virtual reads and per-callback unregister
    /// precede clearing the ArrayList. Failed unregister retains that prefix.
    /// # Safety
    /// Caller roots the same owner on its original published main queue.
    pub unsafe fn clear(&self) -> Result<(), CallbackFailure> {
        let owner = self.owner.as_ref().and_then(Weak::upgrade)
            .expect("live local original ImeDispatcher owner");
        if owner.receiving_dispatcher()?.is_some() {
            let count = self.state.callbacks.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in 0..count {
                let callback = self.state.callbacks.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                let dispatcher = owner.receiving_dispatcher()?.ok_or_else(
                    native_throwable_sdk::null_pointer_failure)?;
                dispatcher.unregister_received_callback(&callback)?;
            }
        }
        let previous = std::mem::take(&mut *self.state.callbacks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(previous);
        Ok(())
    }
}
