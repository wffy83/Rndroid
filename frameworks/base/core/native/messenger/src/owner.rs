// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Messenger.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Handler.MessengerImpl Binder and Messenger.mTarget owner.
//! Current admitted CM/CS path uses Stub.asInterface locally. Remote Message Parcel transport
//! remains explicitly unfinished; it is not replaced by a local registry or reported successful.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use binder::{
    binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode},
    Interface, SpIBinder, StatusCode, WpIBinder,
};
use native_framework_binder_client::{attach_interface, LocalInterface};
use native_handler_runtime::{messenger_abi::MessengerReference, CallbackFailure, Handler};
use native_message_client::Message;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, Once, Weak},
};

const DESCRIPTOR: &str = "android.os.IMessenger";

#[repr(C)]
struct LocalMessenger {
    send: unsafe extern "C" fn(*mut c_void, *const c_void) -> *mut c_void,
}

struct Endpoint {
    // Private backreference has the original Handler identity/Looper but no strong mMessenger
    // cache cycle. Every send restores its PUBLIC view with this same Binder, never a new one.
    handler: Handler,
    binder: Mutex<Option<WpIBinder>>,
}
struct MessengerBinder {
    _owner: Arc<Endpoint>,
}
impl Interface for MessengerBinder {}
impl Remotable for MessengerBinder {
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        // Shared Binder.dump's writer/exception/flush path is not part of this local send
        // delivery. Do not report its unfinished base implementation as a successful dump.
        Err(StatusCode::INVALID_OPERATION)
    }
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(InterfaceClass::new::<Binder<Self>>());
        });
        unsafe { CLASS.expect("IMessenger Binder class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        _: &BorrowedParcel<'_>,
        _: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        if code == 1 {
            // A known but unfinished operation must not use UNKNOWN_TRANSACTION: Java
            // oneway proxies can otherwise turn it into apparent successful delivery.
            eprintln!("Native IMessenger remote Message Parcel receive is not implemented");
            Err(StatusCode::INVALID_OPERATION)
        } else {
            Err(StatusCode::UNKNOWN_TRANSACTION)
        }
    }
}

// Handler's opaque cache lease retains the real Binder, not an endpoint wrapper that can die
// while another process still holds the Binder. All reference operations run in this owner.
unsafe extern "C" fn retain_cached(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<SpIBinder>());
}
unsafe extern "C" fn release_cached(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<SpIBinder>()));
}
fn cached_reference(binder: SpIBinder) -> MessengerReference {
    MessengerReference {
        data: Arc::into_raw(Arc::new(binder)).cast(),
        retain: Some(retain_cached),
        release: Some(release_cached),
    }
}
struct CachedReference(MessengerReference);
impl Drop for CachedReference {
    fn drop(&mut self) {
        unsafe {
            release_cached(self.0.data);
        }
    }
}

struct LocalContext(Weak<Endpoint>);
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalContext>()));
}
unsafe extern "C" fn local_send(context: *mut c_void, message: *const c_void) -> *mut c_void {
    // queryLocalInterface's lease retains the same Binder, whose Rust native implementation
    // retains Endpoint. Upgrade does not depend on the transient Messenger/cache wrapper.
    let owner = (*context.cast::<LocalContext>())
        .0
        .upgrade()
        .expect("live IMessenger Binder");
    let message = Message::from_borrowed(message);
    // Original MessengerImpl.send sets sendingUid BEFORE Handler.sendMessage and does not
    // clear identity or introduce an IPC/observer frame for local Stub.asInterface calls.
    message.set_sending_uid(native_binder_process::calling_uid() as i32);
    let binder = owner
        .binder
        .lock()
        .unwrap()
        .as_ref()
        .expect("published Binder")
        .promote()
        .expect("caller retains original Binder");
    let cached = CachedReference(cached_reference(binder));
    let handler = owner.handler.promote_messenger_target(&cached.0);
    match message.send_to_handler(&handler) {
        Ok(_) => std::ptr::null_mut(), // Original void send ignores Handler's false on quit.
        Err(error) => error.into_owned_handle(),
    }
}
static LOCAL: LocalMessenger = LocalMessenger { send: local_send };

unsafe extern "C" fn factory(
    _: *mut c_void,
    target: *const c_void,
    output: *mut MessengerReference,
) -> *mut c_void {
    let owner = Arc::new(Endpoint {
        handler: Handler::from_owned_native_handle(target),
        binder: Mutex::new(None),
    });
    let mut binder = Binder::new(MessengerBinder {
        _owner: owner.clone(),
    })
    .as_binder();
    *owner.binder.lock().unwrap() = Some(binder.downgrade());
    assert!(
        attach_interface(
            &binder,
            DESCRIPTOR,
            Box::into_raw(Box::new(LocalContext(Arc::downgrade(&owner)))).cast(),
            (&LOCAL as *const LocalMessenger).cast(),
            release_local
        ),
        "local IMessenger Binder"
    );
    output.write(cached_reference(binder));
    std::ptr::null_mut()
}

/// Same original Binder and attached local interface. Clones share this owner.
#[derive(Clone)]
pub struct Messenger(Arc<Target>);

struct Target {
    binder: SpIBinder,
    local: Option<LocalInterface>,
}

impl Messenger {
    pub fn new(target: &Handler) -> Result<Self, CallbackFailure> {
        // Handler retains the exact original Messenger Binder in its own cache.
        let reference = CachedReference(unsafe { target.get_imessenger(factory, std::ptr::null_mut()) }?);
        let binder = unsafe { &*reference.0.data.cast::<SpIBinder>() }.clone();
        Ok(Self::from_owned_binder(binder))
    }

    pub fn from_binder(binder: &SpIBinder) -> Self {
        Self::from_owned_binder(binder.clone())
    }

    fn from_owned_binder(binder: SpIBinder) -> Self {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Self(Arc::new(Target { binder, local }))
    }

    pub fn as_binder(&self) -> SpIBinder {
        self.0.binder.clone()
    }

    pub fn send(&self, message: &Message) -> Result<(), SendError> {
        let local = self.0.local.as_ref().ok_or(SendError::RemoteParcelUnimplemented)?;
        let failure = unsafe { (local.table::<LocalMessenger>().send)(local.context(), message.as_raw()) };
        if failure.is_null() {
            Ok(())
        } else {
            Err(SendError::Runtime(unsafe { CallbackFailure::from_owned_handle(failure) }))
        }
    }
}

#[derive(Debug)]
pub enum SendError {
    Runtime(CallbackFailure),
    RemoteParcelUnimplemented,
}
impl std::fmt::Display for SendError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Runtime(error) => std::fmt::Display::fmt(error, out),
            Self::RemoteParcelUnimplemented => {
                out.write_str("Native IMessenger remote Message Parcel send is not implemented")
            }
        }
    }
}
impl std::error::Error for SendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Runtime(error) => Some(error),
            _ => None,
        }
    }
}
