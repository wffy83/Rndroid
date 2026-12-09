// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CarrierPrivilegesCallbackWrapper and its process-shared weak map.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{DESCRIPTOR, LocalRegistry, Service, null_registry, receive, rethrow, selected};
use binder::binder_impl::{AssociateClass, Binder, BorrowedParcel, InterfaceClass, Remotable};
use binder::{Interface, SpIBinder, Status, StatusCode, WpIBinder};
use binder::unstable_api::AsNative;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, HandlerError};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_binder_process::BinderCallingIdentity;
use parking_lot::ReentrantMutex;
use std::{ffi::c_void, sync::{Arc, Mutex, Once, Weak}};

type CarrierListener = dyn Fn(CarrierEventView<'_>) -> Result<(), CallbackFailure> + Send + Sync;

struct Callback { listener: Box<CarrierListener> }
const CARRIER_DESCRIPTOR: &str = "com.android.internal.telephony.ICarrierPrivilegesCallback";
#[derive(Clone)]
pub struct CarrierCallback(Arc<Callback>);

pub enum CarrierEventView<'a> {
    Privileges(&'a [String], &'a [i32]),
    Service(Option<&'a str>, i32),
}
static MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
static CALLBACKS: Mutex<Vec<(Weak<Callback>, WpIBinder)>> = Mutex::new(Vec::new());
struct Wrapper { callback: Weak<Callback>, executor: HandlerExecutor }
enum Event { Privileges(Vec<String>, Vec<i32>), Service(Option<String>, i32) }
impl Event {
    fn view(&self) -> CarrierEventView<'_> {
        match self {
            Self::Privileges(packages, uids) => CarrierEventView::Privileges(packages, uids),
            Self::Service(package, uid) => CarrierEventView::Service(package.as_deref(), *uid),
        }
    }
}
impl Wrapper {
    fn deliver(&self, mut event: Event) -> binder::Result<()> {
        // Set.copyOf / toSet happen before identity clearing and listener lookup.
        if let Event::Privileges(packages, uids) = &mut event {
            let mut seen = std::collections::HashSet::new(); packages.retain(|value| seen.insert(value.clone()));
            let mut seen = std::collections::HashSet::new(); uids.retain(|value| seen.insert(*value));
        }
        let _identity = BinderCallingIdentity::clear();
        let Some(callback) = self.callback.upgrade() else { return Ok(()); };
        let weak = self.callback.clone();
        // ListenerExecutor retains the selected callback, then checks identity again on run.
        self.executor.execute_fallible(move || {
            if !weak.upgrade().map_or(false, |current| Arc::ptr_eq(&current, &callback)) { return Ok(()); }
            (callback.listener)(event.view())
        }).map_err(admission_failure)
    }
}
fn admission_failure(error: HandlerError) -> Status {
    // Preserve the producer while the shared HandlerExecutor Throwable readout is incomplete.
    let failure = match error { HandlerError::CallbackFailed(error) => error,
        error => CallbackFailure::new(error) };
    crate::native_log_output::error(crate::native_log_output::SYSTEM, "TelephonyRegistryManager",
        &format!("Handler admission failure (Binder exception readout incomplete): {failure}"));
    unsafe extern "C" fn retain(pointer: *mut c_void) { Arc::increment_strong_count(pointer.cast::<CallbackFailure>()); }
    unsafe extern "C" fn release(pointer: *mut c_void) { Arc::decrement_strong_count(pointer.cast::<CallbackFailure>()); }
    let original = unsafe { binder::LocalException::from_owned(Arc::into_raw(Arc::new(failure)).cast_mut().cast(),
        std::ptr::null(), retain, release) };
    Status::from(StatusCode::UNKNOWN_ERROR).with_local_exception(original)
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        1 => ("onCarrierPrivilegesChanged", "AIDL::java::ICarrierPrivilegesCallback::onCarrierPrivilegesChanged::server"),
        2 => ("onCarrierServiceChanged", "AIDL::java::ICarrierPrivilegesCallback::onCarrierServiceChanged::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.telephony.TelephonyRegistryManager$CarrierPrivilegesCallbackWrapper",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _in: *const c_void, _out: *mut c_void, flags: u32, _context: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for Wrapper {
    fn get_descriptor() -> &'static str { CARRIER_DESCRIPTOR }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new(); static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework_binder_dispatch_client::install_header_hooks(class, before_header); CLASS = Some(class);
        });
        unsafe { CLASS.unwrap() }
    }
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let decoded = (|| {
            let event = if code == 1 { Event::Privileges(data.read()?, data.read()?) }
                else { Event::Service(data.read()?, data.read()?) };
            if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
            Ok(event)
        })();
        let result = match decoded {
            Err(error) => dispatch.recover_parcel_decode_failure(error, reply),
            Ok(event) => match self.deliver(event) { Ok(()) => Ok(()),
                Err(error) => dispatch.recover_service_failure(&error, reply) },
        };
        dispatch.finish(data, reply); result
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> { Err(StatusCode::UNKNOWN_TRANSACTION) }
}
/// Creates the original callback identity before registration with TelephonyRegistryManager.
pub fn create_carrier_callback(
    listener: impl Fn(CarrierEventView<'_>) -> Result<(), CallbackFailure> + Send + Sync + 'static,
) -> CarrierCallback {
    CarrierCallback(Arc::new(Callback { listener: Box::new(listener) }))
}

pub(crate) fn add_carrier(callback: &CarrierCallback, handler: Handler, slot: i32,
    package: impl FnOnce() -> binder::Result<String>) -> binder::Result<()> {
    change(callback, Some(handler), slot, package)
}

pub(crate) fn remove_carrier(callback: &CarrierCallback,
    package: impl FnOnce() -> binder::Result<String>) -> binder::Result<()> {
    change(callback, None, -1, package)
}

fn change(callback: &CarrierCallback, handler: Option<Handler>, slot: i32,
    package: impl FnOnce() -> binder::Result<String>) -> binder::Result<()> {
    let add = handler.is_some();
    let _monitor = MONITOR.lock();
    let wrapper = {
        let mut map = CALLBACKS.lock().unwrap_or_else(|error| error.into_inner());
        map.retain(|(key, _)| key.strong_count() != 0);
        let key = Arc::downgrade(&callback.0);
        let index = map.iter().position(|(candidate, _)| candidate.ptr_eq(&key));
        if let Some(handler) = handler {
            if index.and_then(|index| map[index].1.promote()).is_some() {
                drop(map);
                crate::native_log_output::debug(crate::native_log_output::MAIN, "TelephonyRegistryManager",
                    "addCarrierPrivilegesCallback: callback already registered");
                return Ok(());
            }
            drop(map);
            let mut binder = Binder::new(Wrapper {
                callback: key.clone(), executor: HandlerExecutor::new(&handler),
            }).as_binder();
            let weak = binder.downgrade();
            let mut map = CALLBACKS.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(index) = index { map[index] = (key, weak); } else { map.push((key, weak)); }
            Some(binder)
        } else { index.and_then(|index| map.remove(index).1.promote()) }
    };
    let Some(wrapper) = wrapper else { return Ok(()); };
    // Receiver selected before Context argument evaluation, including a null receiver.
    let service = selected();
    (|| {
        let name = package()?;
        let service = service.ok_or_else(null_registry)?;
        match &*service {
            Service::Local(local) => {
                let mut result = None;
                unsafe {
                    (local.table::<LocalRegistry>().carrier)(local.context(), add, slot,
                        wrapper.as_native().cast_mut().cast(), name.as_ptr(), name.len(), receive,
                        (&mut result as *mut Option<binder::Result<()>>).cast());
                }
                result.expect("synchronous Registry carrier call")
            },
            Service::Remote(service) => {
                let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
                let reply = native_binder_death::proxy::transact_with_descriptor(service, &descriptor,
                    if add { 44 } else { 45 }, 0, true, |mut data| {
                        if add { data.write(&slot)?; }
                        data.write(&wrapper)?;
                        data.write(&name)?;
                        if add { data.write(&None::<String>)?; }
                        Ok(())
                    })?;
                native_binder_death::proxy::read_exception(&reply.parcel.unwrap().borrowed())
            },
        }
    })().map_err(rethrow)
}

pub fn notify_carrier_privileges(callback: &SpIBinder, packages: &[String], uids: &[i32]) -> binder::Result<()> {
    notify(callback, Event::Privileges(packages.to_vec(), uids.to_vec()))
}

pub fn notify_carrier_service(callback: &SpIBinder, package: Option<&str>, uid: i32) -> binder::Result<()> {
    notify(callback, Event::Service(package.map(str::to_owned), uid))
}

fn notify(callback: &SpIBinder, event: Event) -> binder::Result<()> {
    if let Ok(local) = Binder::<Wrapper>::try_from(callback.clone()) {
        return local.deliver(event);
    }
    let mut binder = callback.clone();
    if !binder.associate_class(Wrapper::get_class()) {
        return Err(StatusCode::BAD_TYPE.into());
    }
    native_binder_death::proxy::transact(&binder, match event { Event::Privileges(..) => 1, _ => 2 },
        binder::binder_impl::FLAG_ONEWAY, false, |mut data| match &event {
            Event::Privileges(packages, uids) => { data.write(packages)?; data.write(uids) },
            Event::Service(package, uid) => { data.write(package)?; data.write(uid) },
        }).map(|_| ())
}
