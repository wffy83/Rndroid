// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CountryDetector client and Country value, not the CountryDetectorService authority.

#[cfg(native_framework_libcore)]
use crate::native_country_detector_abi;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::FIRST_CALL_TRANSACTION, SpIBinder};
use native_application_abi::{Reference, SharedReference};
use native_binder_death::proxy;
use native_binder_failure_sdk::{self as failure, BinderTransactionFailure};
use native_country_detector_abi::{CountryView, Listener};
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor, MessageQueue};
use native_monitor_client::Monitor;
use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{Arc, Mutex},
};

mod wire;
const DESCRIPTOR: &str = "android.location.ICountryDetector";

/// Original immutable Country fields, constructed by its CREATOR on the same reply cursor.
pub struct Country {
    iso: Vec<u16>,
    source: i32,
    timestamp: i64,
}
impl Country {
    pub(in crate::native_country_detector) fn read(
        parcel: &binder::binder_impl::BorrowedParcel<'_>,
    ) -> Result<Option<Arc<Self>>, CallbackFailure> {
        if proxy::read_int(parcel) == 0 {
            return Ok(None);
        }
        let iso = proxy::read_string16_original(parcel)?;
        let source = proxy::read_int(parcel);
        let timestamp = proxy::read_long(parcel);
        let iso = iso.ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        if !(0..=3).contains(&source) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        // Country.java's Locale.US is not the process/default locale. Reuse the original
        // shared core-libart CaseMapper, including its supplementary/ICU error path.
        let iso = native_core_libart::native_case_mapper::to_upper_case_locale(
            &iso,
            &native_locale_client::LocaleValue::us(),
        )
        .map_err(|error| match error {
            native_core_libart::native_case_mapper::lower::LowerError::Allocation => {
                native_throwable_sdk::out_of_memory_failure()
            }
            other => CallbackFailure::new(other),
        })?
        .unwrap_or(iso);
        Ok(Some(Arc::new(Self {
            iso,
            source,
            timestamp,
        })))
    }
    fn view(value: Option<&Self>) -> CountryView {
        match value {
            Some(value) => CountryView {
                present: true,
                iso: value.iso.as_ptr(),
                length: value.iso.len(),
                source: value.source,
                timestamp: value.timestamp,
            },
            None => CountryView {
                present: false,
                iso: std::ptr::null(),
                length: 0,
                source: 0,
                timestamp: 0,
            },
        }
    }
}

/// Same original manager and per-instance listener map, cached by SystemServiceRegistry.
pub struct CountryDetector {
    service: SpIBinder,
    monitor: Monitor,
    listeners: Mutex<HashMap<usize, wire::ListenerTransport>>,
}
impl CountryDetector {
    /// Original constructor after the Registry's real getServiceOrThrow succeeds.
    pub fn new(service: SpIBinder) -> Arc<Self> {
        Arc::new(Self {
            service,
            monitor: Monitor::new(),
            listeners: Mutex::new(HashMap::new()),
        })
    }
    fn transact(
        &self,
        offset: u32,
        listener: Option<&SpIBinder>,
    ) -> Result<binder::binder_impl::Parcel, BinderTransactionFailure> {
        let reply = failure::transact_with_descriptor(
            &self.service,
            &DESCRIPTOR.to_utf16_vec(),
            FIRST_CALL_TRANSACTION + offset,
            0,
            true,
            |mut parcel| {
                if offset != 0 {
                    failure::write_strong_binder(&mut parcel, listener)?;
                }
                Ok(())
            },
        )?;
        // The original Java proxy does not interpret transact(false) as a second error.
        let parcel = reply
            .parcel
            .expect("synchronous ICountryDetector reply Parcel");
        failure::read_exception(parcel.borrowed_ref())?;
        Ok(parcel)
    }
    fn detect_country(&self) -> Result<Option<Arc<Country>>, CallbackFailure> {
        match self.transact(0, None) {
            Ok(parcel) => Country::read(parcel.borrowed_ref()),
            Err(error) if error.remote_exception => {
                let original = failure::callback_failure_local_exception(error.failure.clone());
                let operations = unsafe {
                    original
                        .readout()
                        .cast::<native_throwable_print_abi::LocalExceptionReadout>()
                        .as_ref()
                }
                .ok_or_else(|| error.failure.clone())?;
                let view = native_throwable_print_abi::BorrowedException {
                    context: original.object(),
                    operations: *operations,
                };
                unsafe {
                    crate::native_log_output::write_exception_utf16(
                        crate::native_log_output::MAIN,
                        6,
                        &"CountryDetector".to_utf16_vec(),
                        &"detectCountry: RemoteException"
                            .to_utf16_vec(),
                        view,
                    )
                }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(None)
            }
            Err(error) => Err(error.failure),
        }
    }
    fn remove(&self, identity: usize) -> Result<(), CallbackFailure> {
        let _guard = self.monitor.enter();
        // Original removes before the Binder call. A RemoteException does not reinsert.
        let transport = self.listeners.lock().unwrap().remove(&identity);
        if let Some(transport) = transport {
            self.transact(2, Some(&transport.binder()))
                .map_err(rethrow)?;
        }
        Ok(())
    }
    fn add(
        &self,
        listener: &Listener,
        source: &SharedReference,
        queue: Option<&MessageQueue>,
    ) -> Result<(), CallbackFailure> {
        // Original addCountryListener constructs this distinct Handler before the map lock.
        let handler = match queue {
            Some(queue) => Handler::new_on_queue(Some(queue))?,
            None => Handler::new_current()?,
        };
        let executor = HandlerExecutor::with_original_class_name(&handler, "android.os.Handler");
        let _guard = self.monitor.enter();
        let identity = listener.object.as_ptr() as usize;
        self.remove(identity)?;
        let transport = wire::ListenerTransport::new(listener.clone(), source.clone(), executor);
        self.transact(1, Some(&transport.binder()))
            .map_err(rethrow)?;
        self.listeners.lock().unwrap().insert(identity, transport);
        Ok(())
    }
    /// API lease of this same successful StaticServiceFetcher allocation.
    pub fn sdk_reference(self: &Arc<Self>) -> Reference {
        // API: M:android.content.Context#getSystemService(Class<T>)
        unsafe extern "C" fn retain(value: *const c_void) {
            Arc::<CountryDetector>::increment_strong_count(value.cast());
        }
        // API: M:android.content.Context#getSystemService(Class<T>)
        unsafe extern "C" fn release(value: *const c_void) {
            Arc::<CountryDetector>::decrement_strong_count(value.cast());
        }
        unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.clone()).cast(),
            retain,
            release,
        ) }
    }
}
fn rethrow(error: BinderTransactionFailure) -> CallbackFailure {
    if error.remote_exception {
        failure::rethrow_callback_failure_from_system_server(error.failure)
    } else {
        error.failure
    }
}

struct Callback {
    listener: Listener,
    // Outside the foreign listener: its final release returns before supplying code can unload.
    source: SharedReference,
}
impl Callback {
    fn deliver(&self, country: Option<Arc<Country>>) -> Result<(), CallbackFailure> {
        let view = Country::view(country.as_deref());
        let error = unsafe { (self.listener.detected)(self.listener.object.as_ptr(), &view) };
        if error.is_null() {
            Ok(())
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }
}

/// # Safety
/// Manager is the Frame-issued CountryDetector. Output borrows the original immutable
/// Country until receive returns; a non-null failure transfers one canonical CF.
// API: M:android.location.CountryDetector#detectCountry()
#[no_mangle]
pub unsafe extern "C" fn native_country_detector_detect(
    manager: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const CountryView),
    output: *mut c_void,
) -> *mut c_void {
    match (*manager.cast::<CountryDetector>()).detect_country() {
        Ok(country) => {
            receive(output, &Country::view(country.as_deref()));
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
/// # Safety
/// Manager/listener/source are paired live API objects. Optional queue is a borrowed
/// shared Runtime MessageQueue, retained by its newly constructed Handler.
// API: M:android.location.CountryDetector#addCountryListener(android.location.CountryListener,android.os.Looper)
#[no_mangle]
pub unsafe extern "C" fn native_country_detector_add(
    manager: *const c_void,
    listener: *const Listener,
    source: *const SharedReference,
    queue: *const c_void,
) -> *mut c_void {
    // Adopt one cloned queue lease passed by the SDK, including all failure returns.
    let queue = (!queue.is_null()).then(|| MessageQueue::from_owned_native_handle(queue));
    (*manager.cast::<CountryDetector>())
        .add(&*listener, &*source, queue.as_ref())
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
