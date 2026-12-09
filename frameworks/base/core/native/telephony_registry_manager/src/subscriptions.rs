// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/telephony/TelephonyRegistryManager.java
// Copyright (C) 2019 The Android Open Source Project

//! Original per-TelephonyRegistryManager subscription map and listener Stub.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{DESCRIPTOR, LocalRegistry, Service, SubscriptionChange, null_registry, receive, rethrow, selected};
use native_subscription_listener_sdk::{OnSubscriptionsChangedListener, SubscriptionListenerReference};
use native_binder_process::BinderCallingIdentity;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use binder::{Interface, SpIBinder, StatusCode};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable};
use binder::unstable_api::AsNative;
use std::{collections::HashMap, ffi::c_void, sync::{Mutex, Once}};

const LISTENER: &str = "com.android.internal.telephony.IOnSubscriptionsChangedListener";
pub(crate) struct SubscriptionRegistrations { callbacks: Mutex<HashMap<usize, SpIBinder>> }
struct Wrapper {
    listener: SubscriptionListenerReference,
    post: Option<HandlerExecutor>,
    reject_on_closed: bool,
}
impl Wrapper {
    fn call_listener(listener: &SubscriptionListenerReference) -> Result<(), CallbackFailure> {
        let failure = unsafe { (listener.changed)(listener.object.as_reference().as_ptr()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    fn invoke(&self) -> binder::Result<()> {
        let _identity = BinderCallingIdentity::clear();
        let result = match &self.post {
            None => Self::call_listener(&self.listener),
            Some(executor) => {
                // The queued Runnable strongly retains the listener independently of removal.
                let listener = self.listener.clone();
                let result = if self.reject_on_closed {
                    executor.execute_fallible_classified("android.os.Handler",
                        move || Self::call_listener(&listener))
                } else {
                    executor.execute_fallible(move || Self::call_listener(&listener))
                };
                match result {
                    Ok(()) => Ok(()),
                    Err(HandlerError::QueueClosed) if !self.reject_on_closed => Ok(()),
                    Err(HandlerError::CallbackFailed(error)) => Err(error),
                    Err(error) => Err(CallbackFailure::new(error)),
                }
            }
        };
        result.map_err(native_binder_death::failure::callback_failure_to_status)
    }
}
fn endpoint() -> Endpoint { Endpoint {
    binder_class: "android.telephony.TelephonyRegistryManager$1", method_name: "onSubscriptionsChanged",
    transaction_code: 1, trace_name: Some("AIDL::java::IOnSubscriptionsChangedListener::onSubscriptionsChanged::server"),
} }
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, _: *mut c_void) -> *mut c_void {
    if code == 1 { native_framework_binder_dispatch_client::preopen(endpoint(), flags) }
    else { std::ptr::null_mut() }
}
impl Remotable for Wrapper {
    fn get_descriptor() -> &'static str { LISTENER }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new(); static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("subscription listener class") }
    }
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        if code != 1 { return Err(StatusCode::UNKNOWN_TRANSACTION); }
        let mut dispatch = Transaction::enter(endpoint())?;
        // This no-argument Java AIDL transaction has no enforceNoDataAvail call.
        let result = match self.invoke() {
            Ok(()) => Ok(()), Err(error) => dispatch.recover_service_failure(&error, reply),
        };
        dispatch.finish(data, reply); result // Original oneway, no success reply.
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
impl SubscriptionRegistrations {
    pub(crate) fn new() -> Self {
        Self { callbacks: Mutex::new(HashMap::new()) }
    }

    /// KeepaliveStatsTracker supplies the original direct executor.
    pub(crate) fn add_direct(&self, listener: &OnSubscriptionsChangedListener,
        package: impl FnOnce() -> binder::Result<String>, tag: Option<&str>) -> binder::Result<()> {
        self.change(true, listener, None, false, package, tag)
    }

    /// Original caller-supplied r -> handler.post(r), which ignores a false post result.
    pub(crate) fn add_with_handler_post(&self, listener: &OnSubscriptionsChangedListener,
        handler: &Handler, package: impl FnOnce() -> binder::Result<String>,
        tag: Option<&str>) -> binder::Result<()> {
        self.change(true, listener, Some(handler), false, package, tag)
    }

    /// NetworkPolicyManagerService uses HandlerExecutor's rejection contract.
    pub(crate) fn add_with_handler_executor(&self, listener: &OnSubscriptionsChangedListener,
        handler: &Handler, package: impl FnOnce() -> binder::Result<String>,
        tag: Option<&str>) -> binder::Result<()> {
        self.change(true, listener, Some(handler), true, package, tag)
    }

    pub(crate) fn remove(&self, listener: &OnSubscriptionsChangedListener,
        package: impl FnOnce() -> binder::Result<String>) -> binder::Result<()> {
        self.change(false, listener, None, false, package, None)
    }

    fn change(&self, add: bool, listener: &OnSubscriptionsChangedListener, handler: Option<&Handler>,
        reject_on_closed: bool, package: impl FnOnce() -> binder::Result<String>,
        tag: Option<&str>) -> binder::Result<()> {
        let post = handler.map(HandlerExecutor::new);
        let listener = listener.reference();
        let key = listener.object.as_reference().as_ptr() as usize;
        let found = self.callbacks.lock().unwrap_or_else(|error| error.into_inner()).contains_key(&key);
        if add && found {
            crate::native_log_output::debug(0 /* MAIN */, "TelephonyRegistryManager",
                "addOnSubscriptionsChangedListener listener already present");
            return Ok(());
        }
        if !add && !found { return Ok(()); }

        // ConcurrentHashMap.get and put are separate operations in AOSP.
        let added = if add {
            let binder = Binder::new(Wrapper {
                listener: listener.clone(), post, reject_on_closed,
            }).as_binder();
            let old = self.callbacks.lock().unwrap_or_else(|error| error.into_inner())
                .insert(key, binder.clone());
            drop(old);
            Some(binder)
        } else {
            None
        };
        let service = selected();
        (|| {
            let name = package()?;
            // Remove rereads the map after the original package getter. A concurrent
            // removal can leave a null callback for the service.
            let callback = if add { added } else {
                self.callbacks.lock().unwrap_or_else(|error| error.into_inner()).get(&key).cloned()
            };
            let service = service.ok_or_else(null_registry)?;
            match &*service {
                Service::Local(local) => {
                    let change = SubscriptionChange {
                        add,
                        callback: callback.as_ref().map_or(std::ptr::null_mut(),
                            |value| value.as_native().cast_mut().cast()),
                        package: name.as_ptr(), package_len: name.len(),
                        tag: tag.map_or(std::ptr::null(), str::as_ptr), tag_len: tag.map_or(0, str::len),
                    };
                    let mut result = None;
                    unsafe {
                        (local.table::<LocalRegistry>().subscriptions)(local.context(), &change, receive,
                            (&mut result as *mut Option<binder::Result<()>>).cast());
                    }
                    result.expect("synchronous Registry subscription call")
                },
                Service::Remote(service) => {
                    let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
                    let reply = native_binder_death::proxy::transact_with_descriptor(service,
                        &descriptor, if add { 1 } else { 3 }, 0, true, |mut data| {
                            data.write(&name)?;
                            if add { data.write(&tag)?; }
                            data.write(&callback)
                        })?;
                    native_binder_death::proxy::read_exception(
                        reply.parcel.expect("synchronous Registry reply").borrowed_ref())
                }
            }?;
            if !add {
                let old = self.callbacks.lock().unwrap_or_else(|error| error.into_inner()).remove(&key);
                drop(old);
            }
            Ok(())
        })().map_err(rethrow)
    }
}

pub fn notify_subscriptions_changed(callback: &SpIBinder) -> binder::Result<()> {
    if let Ok(local) = Binder::<Wrapper>::try_from(callback.clone()) {
        return local.invoke();
    }
    let descriptor: Vec<u16> = LISTENER.to_utf16_vec();
    native_binder_death::proxy::transact_with_descriptor(callback, &descriptor, 1,
        binder::binder_impl::FLAG_ONEWAY, false, |_| Ok(())).map(|_| ())
}
