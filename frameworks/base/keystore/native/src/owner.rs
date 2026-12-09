// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AndroidKeyStore loaded namespace and per-instance KeyStore2 service/retry owner.
//! No Java provider/reflection mechanism or substitute daemon. Blocking state uses the shared
//! Framework owner; complete Throwable creation/printing remains an integration gap.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_android_keystore;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_binder_death::BinderFailure;
use native_monitor_client::Monitor;
use std::{cell::RefCell, ffi::c_void, ptr::NonNull, sync::Arc};
mod exception;
use exception::KeyStoreException;

/// Original android.security.KeyStore. This class has no constructor fields and
/// its KEY_STORE is distinct from the per-instance KeyStore2 proxy/retry owner.
pub struct KeyStore;
impl KeyStore {
    /// Same original static object. Construction does not look up keystore2 or
    /// perform an authorization request; those methods remain their own owners.
    pub fn get_instance() -> Arc<Self> {
        static KEY_STORE: std::sync::Mutex<Option<Arc<KeyStore>>> = std::sync::Mutex::new(None);
        let mut field = KEY_STORE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(field.get_or_insert_with(|| Arc::new(KeyStore)))
    }
}

type ProxyBegin = unsafe extern "C" fn(*const c_void, u32) -> bool;

extern "C" {
    fn native_framework_binder_proxy_begin(binder: *const c_void, flags: u32) -> bool;
}

macro_rules! transport_entries {
    ($($entries:tt)*) => {
        #[cfg(all(target_os = "android", native_framework_libcore))]
        crate::native_lazy_cpp::bind! { crate::native_lazy_cpp::KEYSTORE; $($entries)* }
        #[cfg(not(all(target_os = "android", native_framework_libcore)))]
        extern "C" { $($entries)* }
    };
}

transport_entries! {
    fn native_keystore_transport_create(binder: *mut c_void, begin: ProxyBegin) -> *mut c_void;
    fn native_keystore_transport_destroy(service: *mut c_void);
    fn native_keystore_transport_delete(service: *mut c_void, ns: i32, alias: *const u16,
        length: usize, context: *mut c_void,
        result: unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const u8, usize));
    fn native_keystore_transport_import_unsecured_sp_key(
        service: *mut c_void, ns: i32, alias: *const u16, length: usize,
        material: *const u8, material_length: usize, rollback_resistant: bool,
        context: *mut c_void,
        result: unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const u8, usize));
    fn native_keystore_transport_decrypt(service: *mut c_void, ns: i32, alias: *const u16,
        length: usize, blob: *const u8, blob_length: usize, context: *mut c_void,
        result: unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const u8, usize,
            *const u8, usize));
}
struct Service(NonNull<c_void>);
// Generated C++ Binder proxy supports concurrent transactions and owns its strong reference.
unsafe impl Send for Service {}
unsafe impl Sync for Service {}
impl Drop for Service {
    fn drop(&mut self) { unsafe { native_keystore_transport_destroy(self.0.as_ptr()); } }
}
impl Service {
    fn delete(&self, namespace: i32, alias: &[u16]) -> Result<(), BinderFailure> {
        Self::status(|context, receive| unsafe {
            native_keystore_transport_delete(self.0.as_ptr(), namespace, alias.as_ptr(),
                alias.len(), context, receive)
        })
    }
    fn import_unsecured_sp_key(&self, namespace: i32, alias: &[u16], key: &[u8],
        rollback_resistant: bool) -> Result<(), BinderFailure> {
        Self::status(|context, receive| unsafe {
            native_keystore_transport_import_unsecured_sp_key(self.0.as_ptr(), namespace,
                alias.as_ptr(), alias.len(), key.as_ptr(), key.len(), rollback_resistant,
                context, receive)
        })
    }
    fn status(call: impl FnOnce(*mut c_void,
        unsafe extern "C" fn(*mut c_void, i32, i32, i32, *const u8, usize)))
        -> Result<(), BinderFailure> {
        unsafe extern "C" fn receive(context: *mut c_void, exception_code: i32,
            transaction_error: i32, service_specific_error: i32, message: *const u8, length: usize) {
            let value = if exception_code == 0 { Ok(()) } else {
                let message = if length == 0 { &[] } else { std::slice::from_raw_parts(message, length) };
                Err(BinderFailure { exception_code, transaction_error, service_specific_error,
                    message: String::from_utf8_lossy(message).into_owned() })
            };
            *context.cast::<Option<Result<(), BinderFailure>>>() = Some(value);
        }
        let mut result = None;
        call((&mut result as *mut Option<Result<(), BinderFailure>>).cast(), receive);
        result.expect("synchronous generated Keystore AIDL result")
    }
    fn decrypt(&self, namespace: i32, alias: &[u16], blob: &[u8])
        -> Result<Vec<u8>, BinderFailure> {
        unsafe extern "C" fn receive(context: *mut c_void, exception_code: i32,
            transaction_error: i32, service_specific_error: i32, message: *const u8,
            message_length: usize, bytes: *const u8, length: usize) {
            let message = if message_length == 0 { &[] }
                else { std::slice::from_raw_parts(message, message_length) };
            let value = if exception_code == 0 {
                Ok(if length == 0 { Vec::new() }
                    else { std::slice::from_raw_parts(bytes, length).to_vec() })
            } else {
                Err(BinderFailure { exception_code, transaction_error, service_specific_error,
                    message: String::from_utf8_lossy(message).into_owned() })
            };
            *context.cast::<Option<Result<Vec<u8>, BinderFailure>>>() = Some(value);
        }
        let mut result = None;
        unsafe { native_keystore_transport_decrypt(self.0.as_ptr(), namespace,
            alias.as_ptr(), alias.len(), blob.as_ptr(), blob.len(),
            (&mut result as *mut Option<Result<Vec<u8>, BinderFailure>>).cast(), receive); }
        result.expect("synchronous generated Keystore AIDL result")
    }
}

struct InterruptFailure(native_thread_client::Failure);
// Thread's producer contract allows cross-thread ownership; preserve the original payload.
unsafe impl Send for InterruptFailure {}
unsafe impl Sync for InterruptFailure {}
impl Drop for InterruptFailure {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy { unsafe { destroy(self.0.payload); } }
    }
}
// Current RKS catch only exposes the outer message. Keep the typed cause alive for the
// remaining shared Throwable readout, rather than discarding it or replacing it with text.
#[allow(dead_code)]
enum Failure {
    // The original KeyStore2 catch creates a fresh exception WITHOUT chaining the caught Binder
    // failure. Its mapped message, internal code and RKP status belong to this shared owner.
    KeyStore(KeyStoreException),
    Binder(BinderFailure),
    MissingService,
    Interrupt(InterruptFailure),
}

struct KeyStore2 { monitor: Monitor, service: RefCell<Option<Arc<Service>>> }
// Cache access is always under the original synchronized getService monitor.
unsafe impl Sync for KeyStore2 {}
impl KeyStore2 {
    fn new() -> Self { Self { monitor: Monitor::new(), service: RefCell::new(None) } }
    fn service(&self, retry: bool) -> Result<Arc<Service>, Failure> {
        let _guard = self.monitor.enter();
        if !retry {
            if let Some(service) = self.service.borrow().as_ref() { return Ok(service.clone()); }
        }
        let binder = native_framework_service_manager::get_service(
            "android.system.keystore2.IKeystoreService/default").map_err(Failure::Binder)?;
        let service = binder.as_ref().map(|binder| Arc::new(Service(NonNull::new(unsafe {
            native_keystore_transport_create(binder.as_raw().cast(), native_framework_binder_proxy_begin)
        }).expect("generated Keystore proxy allocation"))));
        let previous = self.service.replace(service.clone());
        // The generated proxy's last-reference release may execute foreign code. End the
        // RefCell borrow first; the original monitor remains recursively reentrant.
        drop(previous);
        // Original assignment occurs before mBinder.asBinder/requireNonNull failure. Do not
        // reuse the stale proxy or retry absence.
        if let Some(binder) = &binder { native_framework_binder_client::allow_blocking(binder); }
        service.ok_or(Failure::MissingService)
    }
    fn delete(&self, namespace: i32, alias: &[u16]) -> Result<(), Failure> {
        self.request(|service| service.delete(namespace, alias))
    }
    fn decrypt(&self, namespace: i32, alias: &[u16], blob: &[u8]) -> Result<Vec<u8>, Failure> {
        self.request(|service| service.decrypt(namespace, alias, blob))
    }
    fn import_unsecured_sp_key(&self, namespace: i32, alias: &[u16], key: &[u8],
        rollback_resistant: bool) -> Result<(), Failure> {
        self.request(|service| service.import_unsecured_sp_key(namespace, alias, key,
            rollback_resistant))
    }
    fn request<T>(&self, request: impl Fn(&Service) -> Result<T, BinderFailure>)
        -> Result<T, Failure> {
        let mut service = self.service(false)?;
        for attempt in 0..2 {
            match request(&service) {
                Ok(value) => return Ok(value),
                Err(error) if error.exception_code == binder::ExceptionCode::SERVICE_SPECIFIC as i32 =>
                    return Err(Failure::KeyStore(KeyStoreException::from_service(
                        error.service_specific_error, &error.message))),
                Err(error) if error.is_remote_aidl_exception() => {
                    if attempt == 1 {
                        // Complete Log.e(Throwable) is still gated on the shared exception
                        // graph, not a fabricated stack here. The next exception does NOT
                        // chain this caught RemoteException; only its message is copied.
                        crate::native_log_output::error(crate::native_log_output::MAIN, "KeyStore",
                            "Cannot connect to Keystore daemon.");
                        return Err(Failure::KeyStore(KeyStoreException::remote_retry_exhausted(
                            &error.message)));
                    }
                    crate::native_log_output::warning(crate::native_log_output::MAIN, "KeyStore",
                        "Looks like we may have lost connection to the Keystore daemon.");
                    crate::native_log_output::warning(crate::native_log_output::MAIN, "KeyStore",
                        "Retrying after giving Keystore 50ms to recover.");
                    preserving_sleep()?;
                    service = self.service(true)?;
                },
                Err(error) => return Err(Failure::Binder(error)),
            }
        }
        unreachable!("at most one original Keystore retry")
    }
}
fn preserving_sleep() -> Result<(), Failure> {
    let mut interrupted = false;
    // The Java Calendar is never advanced within this loop; target minus that same snapshot
    // remains 50ms, even after an interrupt. No Calendar/provider internal graph is needed.
    loop {
        match native_thread_client::sleep(50, 0) {
            Ok(()) => break,
            Err(native_thread_client::SleepError::Interrupted) => interrupted = true,
            Err(_) => break, // Original IllegalArgumentException catch.
        }
    }
    if interrupted {
        let failure = native_thread_client::Thread::current().interrupt();
        if !failure.payload.is_null() { return Err(Failure::Interrupt(InterruptFailure(failure))); }
    }
    Ok(())
}

struct AndroidKeyStore { namespace: i32, service: KeyStore2 }
struct DeleteFailure { key_store_exception: bool, message: Option<Vec<u16>>, cause: Failure }
struct DecryptFailure { cause: Failure }
impl AndroidKeyStore {
    fn delete(&self, alias: &[u16]) -> Result<(), DeleteFailure> {
        match self.service.delete(self.namespace, alias) {
            Ok(()) | Err(Failure::KeyStore(KeyStoreException { code: 7, .. })) => Ok(()),
            Err(cause @ Failure::KeyStore(_)) => {
                let mut message: Vec<u16> = "Failed to delete entry: ".to_utf16_vec();
                message.extend_from_slice(alias);
                Err(DeleteFailure { key_store_exception: true, message: Some(message), cause })
            },
            Err(cause) => Err(DeleteFailure { key_store_exception: false, message: None, cause }),
        }
    }
    fn decrypt(&self, alias: &[u16], blob: &[u8]) -> Result<Vec<u8>, DecryptFailure> {
        self.service.decrypt(self.namespace, alias, blob).map_err(|cause| DecryptFailure { cause })
    }
}
#[no_mangle]
pub extern "C" fn native_android_keystore_load(namespace: i32) -> *mut c_void {
    // engineLoad selects a new KeyStore2 each time, with no service lookup, IPC or worker thread.
    Box::into_raw(Box::new(AndroidKeyStore { namespace, service: KeyStore2::new() })).cast()
}
#[no_mangle]
/// # Safety
/// Transfers the sole store handle returned by load; no calls or borrows may remain live.
pub unsafe extern "C" fn native_android_keystore_release(store: *mut c_void) {
    drop(Box::from_raw(store.cast::<AndroidKeyStore>()));
}
#[no_mangle]
/// # Safety
/// Borrow a live store and a non-null readable UTF-16 span for this synchronous call.
/// A non-null result transfers one failure handle, to be released by its matching operation.
pub unsafe extern "C" fn native_android_keystore_delete(store: *const c_void,
    alias: *const u16, length: usize) -> *mut c_void {
    match (*store.cast::<AndroidKeyStore>()).delete(std::slice::from_raw_parts(alias, length)) {
        Ok(()) => std::ptr::null_mut(), Err(error) => Box::into_raw(Box::new(error)).cast(),
    }
}
#[no_mangle]
/// # Safety
/// Borrows a live store, UTF-16 alias and encrypted blob for this synchronous call. The
/// callback copies any successful plaintext before return; a non-null error is owner-released.
pub unsafe extern "C" fn native_android_keystore_decrypt(store: *const c_void,
    alias: *const u16, alias_len: usize, blob: *const u8, blob_len: usize,
    output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u8, usize))
    -> *mut c_void {
    match (*store.cast::<AndroidKeyStore>()).decrypt(
        std::slice::from_raw_parts(alias, alias_len), std::slice::from_raw_parts(blob, blob_len)) {
        Ok(bytes) => { receive(output, bytes.as_ptr(), bytes.len()); std::ptr::null_mut() },
        Err(error) => Box::into_raw(Box::new(error)).cast(),
    }
}

/// AndroidKeyStoreSpi.setEntry for the original SID-free, encryption-critical
/// synthetic password key. The caller retains the actual generated key bytes.
/// # Safety
/// All input spans and the loaded store are live and the exception slot is writable.
// API: M:java.security.KeyStore#setEntry(String,java.security.KeyStore.Entry,java.security.KeyStore.ProtectionParameter)
#[no_mangle]
pub unsafe extern "C" fn native_android_keystore_import_unsecured_sp_key(store: *const c_void,
    alias: *const u16, alias_len: usize, material: *const u8, material_len: usize,
    rollback_resistant: bool, checked_exception: *mut bool) -> *mut c_void {
    let store = &*store.cast::<AndroidKeyStore>();
    let alias = std::slice::from_raw_parts(alias, alias_len);
    let key = std::slice::from_raw_parts(material, material_len);
    match store.service.import_unsecured_sp_key(store.namespace, alias, key, rollback_resistant) {
        Ok(()) => std::ptr::null_mut(),
        Err(cause) => {
            checked_exception.write(matches!(cause, Failure::KeyStore(_)));
            Box::into_raw(Box::new(DecryptFailure { cause })).cast()
        }
    }
}
#[no_mangle]
/// # Safety
/// Transfers one non-null error returned by native_android_keystore_decrypt.
pub unsafe extern "C" fn native_android_keystore_decrypt_failure_release(error: *mut c_void) {
    drop(Box::from_raw(error.cast::<DecryptFailure>()));
}
#[no_mangle]
/// # Safety
/// Borrows one live decrypt failure; description is emitted synchronously.
pub unsafe extern "C" fn native_android_keystore_decrypt_failure_describe(error: *const c_void,
    output: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let description = match &(*error.cast::<DecryptFailure>()).cause {
        Failure::KeyStore(value) => format!("{value:?}"),
        Failure::Binder(value) => format!("{value:?}"),
        Failure::MissingService => "Keystore service missing".to_owned(),
        Failure::Interrupt(_) => "Keystore retry interrupted".to_owned(),
    };
    emit(output, description.as_ptr(), description.len());
}
#[no_mangle]
/// # Safety
/// error borrows a live failure returned by delete; it must not be released during this call.
pub unsafe extern "C" fn native_android_keystore_failure_is_key_store(error: *const c_void) -> bool {
    (*error.cast::<DeleteFailure>()).key_store_exception
}
#[no_mangle]
/// # Safety
/// Borrow a live failure and valid callback/context. The UTF-16 span is callback-scoped;
/// the callback must neither unwind nor destroy the borrowed failure.
pub unsafe extern "C" fn native_android_keystore_failure_message(error: *const c_void,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> bool {
    if let Some(message) = &(*error.cast::<DeleteFailure>()).message {
        receive(context, message.as_ptr(), message.len()); true
    } else { false }
}
#[no_mangle]
/// # Safety
/// Borrow a live checked delete failure, as confirmed by failure_is_key_store. The callback
/// cannot unwind or release the failure; the returned message is borrowed only during callback.
pub unsafe extern "C" fn native_android_keystore_failure_cause_message(error: *const c_void,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> bool {
    match &(*error.cast::<DeleteFailure>()).cause {
        Failure::KeyStore(cause) => match &cause.message {
            Some(message) => { receive(context, message.as_ptr(), message.len()); true },
            None => false,
        },
        _ => unreachable!("checked SPI delete failure has an Android KeyStoreException cause"),
    }
}
#[no_mangle]
/// # Safety
/// Borrow a live checked delete failure, as confirmed by failure_is_key_store. This is the
/// original platform internal error code, not KeyStoreException.getNumericErrorCode.
pub unsafe extern "C" fn native_android_keystore_failure_cause_code(error: *const c_void) -> i32 {
    match &(*error.cast::<DeleteFailure>()).cause {
        Failure::KeyStore(cause) => cause.code,
        _ => unreachable!("checked SPI delete failure has an Android KeyStoreException cause"),
    }
}
#[no_mangle]
/// # Safety
/// Transfers the sole non-null failure handle; no other call may still borrow it.
pub unsafe extern "C" fn native_android_keystore_failure_release(error: *mut c_void) {
    drop(Box::from_raw(error.cast::<DeleteFailure>()));
}
