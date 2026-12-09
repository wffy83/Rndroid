// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless CountryDetector SDK. Manager/listener/queue state remains in shared Framework.
#![deny(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_country_detector_abi;
use native_application_abi::{Reference, SharedReference};
use native_country_detector_abi::{CountryView, Listener};
use native_handler_runtime::{CallbackFailure, MessageQueue};
use std::{ffi::c_void, sync::Arc};

/// Immutable Country parcel fields; no detection algorithm or default state lives here.
#[derive(Clone)]
pub struct Country {
    iso: Vec<u16>,
    source: i32,
    timestamp: i64,
}
impl Country {
    /// Original Country.getCountryIso, with unmodified UTF-16 content.
    pub fn country_iso(&self) -> &[u16] {
        &self.iso
    }
    /// Original source field.
    pub fn source(&self) -> i32 {
        self.source
    }
    /// Original elapsed-realtime timestamp, not the callback receipt time.
    pub fn timestamp(&self) -> i64 {
        self.timestamp
    }
    unsafe fn copy(view: &CountryView) -> Result<Option<Self>, CallbackFailure> {
        if !view.present {
            return Ok(None);
        }
        let mut iso = Vec::new();
        iso.try_reserve_exact(view.length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        if view.length != 0 {
            iso.extend_from_slice(std::slice::from_raw_parts(view.iso, view.length));
        }
        Ok(Some(Self {
            iso,
            source: view.source,
            timestamp: view.timestamp,
        }))
    }
}
type Consumer = dyn Fn(Option<Country>) -> Result<(), CallbackFailure> + Send + Sync;
struct Callback(Box<Consumer>);
/// Original CountryListener allocation. Cloning preserves the same callback identity.
#[derive(Clone)]
pub struct CountryListener {
    listener: Listener,
    source: SharedReference,
}
impl CountryListener {
    /// Retains supplying APP code outside its callback allocation until final release returns.
    pub fn new(
        source: &SharedReference,
        callback: impl Fn(Option<Country>) -> Result<(), CallbackFailure> + Send + Sync + 'static,
    ) -> Self {
        Self {
            listener: Listener {
                object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                    Arc::into_raw(Arc::new(Callback(Box::new(callback)))).cast(),
                    retain,
                    release,
                )) },
                detected,
            },
            source: source.clone(),
        }
    }
}
// API: M:android.location.CountryListener#onCountryDetected(android.location.Country)
unsafe extern "C" fn retain(value: *const c_void) {
    Arc::<Callback>::increment_strong_count(value.cast());
}
// API: M:android.location.CountryListener#onCountryDetected(android.location.Country)
unsafe extern "C" fn release(value: *const c_void) {
    Arc::<Callback>::decrement_strong_count(value.cast());
}
// API: M:android.location.CountryListener#onCountryDetected(android.location.Country)
unsafe extern "C" fn detected(value: *const c_void, country: *const CountryView) -> *mut c_void {
    Country::copy(&*country)
        .and_then(|country| ((*value.cast::<Callback>()).0)(country))
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Opaque reference to the successful original StaticServiceFetcher manager.
#[derive(Clone)]
pub struct CountryDetector(Reference);
impl CountryDetector {
    /// Adopts a manager reference issued only by the original Framework Registry.
    /// # Safety
    /// Reference is the live CountryDetector returned by Context.getSystemService.
    pub unsafe fn from_reference(value: Reference) -> Self {
        Self(value)
    }
    /// Original RemoteException-only catch; actual null Country remains null.
    pub fn detect_country(&self) -> Result<Option<Country>, CallbackFailure> {
        // API: M:android.location.CountryDetector#detectCountry()
        unsafe extern "C" fn receive(out: *mut c_void, view: *const CountryView) {
            *out.cast::<Result<Option<Country>, CallbackFailure>>() = Country::copy(&*view);
        }
        let mut result = Ok(None);
        let error = unsafe {
            native_country_detector_detect(
                self.0.as_ptr(),
                receive,
                (&mut result as *mut Result<Option<Country>, CallbackFailure>).cast(),
            )
        };
        if error.is_null() {
            result
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }
    /// Original Handler(looper) or Handler() and synchronous registration/Remote rethrow.
    pub fn add_country_listener(
        &self,
        listener: &CountryListener,
        queue: Option<&MessageQueue>,
    ) -> Result<(), CallbackFailure> {
        let error = unsafe {
            native_country_detector_add(
                self.0.as_ptr(),
                &listener.listener,
                &listener.source,
                queue.map_or(std::ptr::null(), |queue| {
                    queue.clone().into_owned_native_handle()
                }),
            )
        };
        complete(error)
    }
}
fn complete(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
extern "C" {
    fn native_country_detector_detect(
        manager: *const c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const CountryView),
        output: *mut c_void,
    ) -> *mut c_void;
    fn native_country_detector_add(
        manager: *const c_void,
        listener: *const Listener,
        source: *const SharedReference,
        queue: *const c_void,
    ) -> *mut c_void;
}
