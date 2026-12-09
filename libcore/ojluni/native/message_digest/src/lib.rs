// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MessageDigest Delegate in Framework. Conscrypt owns the selected SPI/EVP state.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod security;
mod secure_random;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::{ffi::c_void, sync::{Arc, atomic::{AtomicI32, Ordering}}};

fn provider_failure(failure: native_conscrypt::EngineFailure) -> CallbackFailure {
    use native_conscrypt::EngineFailure;

    match failure {
        EngineFailure::ContextAllocation => native_throwable_sdk::out_of_memory_message(Some(
            &"Unable create a EVP_MD_CTX".to_utf16_vec())),
        EngineFailure::OutputAllocation => native_throwable_sdk::out_of_memory_failure(),
        EngineFailure::Crypto { class, message } => {
            let message = message.to_utf16_vec();
            match class {
                Some(class) => native_throwable_sdk::exception_message(Some(&message), Some(class))
                    .map_or_else(|failure| failure, |throwable| throwable.into_callback_failure()),
                None => native_throwable_sdk::runtime_exception_message(Some(&message)),
            }
        }
    }
}

/// One original Delegate; its object monitor is not Conscrypt's separate SPI monitor.
pub struct MessageDigest {
    monitor: Monitor,
    engine: native_conscrypt::Sha1,
    state: AtomicI32,
}
impl MessageDigest {
    /// Original null algorithm check before Security.getImpl/provider construction.
    pub fn get_instance(algorithm: Option<&[u16]>) -> Result<Arc<Self>, CallbackFailure> {
        let algorithm = algorithm.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"null algorithm name".to_utf16_vec())))?;
        let engine = security::message_digest(algorithm)?;
        Ok(Arc::new(Self { monitor: Monitor::new(), engine, state: AtomicI32::new(0) }))
    }
    /// Original update(byte[]) on the same Delegate/SPI, including null input failure.
    pub fn update(&self,input:Option<&[u8]>)->Result<(),CallbackFailure>{
        let input=input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.engine.update(input).map_err(provider_failure)?;
        self.state.store(1, Ordering::Relaxed);
        Ok(())
    }
    /// Original digest(), preserving state after a failed engineDigest.
    pub fn digest_without_input(&self)->Result<Vec<u8>,CallbackFailure>{
        let output = self.engine.digest().map_err(provider_failure)?;
        self.state.store(0, Ordering::Relaxed);
        Ok(output)
    }
    /// Original digest(byte[]): update first, then finalize/reset the same engine.
    pub fn digest(&self,input:Option<&[u8]>)->Result<Vec<u8>,CallbackFailure>{
        self.update(input)?;self.digest_without_input()
    }

}
// API: M:java.security.MessageDigest#getInstance(String)
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<MessageDigest>()); }
// API: M:java.security.MessageDigest#getInstance(String)
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<MessageDigest>())); }

/// Original getInstance returns its same object and its original monitor capability.
/// # Safety
/// Algorithm units are borrowed; output is uninitialized and monitor writable on success.
// API: M:java.security.MessageDigest#getInstance(String)
#[no_mangle]
pub unsafe extern "C" fn native_message_digest_sdk_new(algorithm: *const u16, length: usize,
    present: bool, output: *mut native_application_abi::Reference, monitor: *mut *mut c_void) -> *mut c_void {
    let algorithm = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(algorithm, length)) };
    match MessageDigest::get_instance(algorithm) {
        Ok(value) => {
            *monitor = value.monitor.borrowed_native_handle();
            output.write(unsafe { native_application_abi::Reference::from_raw_parts(Arc::into_raw(value).cast(), retain, release) });
            std::ptr::null_mut()
        }, Err(error) => error.into_owned_handle(),
    }
}
/// Original digest on the same Delegate; nullable input is not silently replaced by empty input.
/// # Safety
/// owner and present input stay live through the synchronous non-unwinding output callback.
// API: M:java.security.MessageDigest#digest(byte[])
#[no_mangle]
pub unsafe extern "C" fn native_message_digest_sdk_digest(owner: *const c_void,
    input: *const u8, length: usize, present: bool, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> *mut c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match (*owner.cast::<MessageDigest>()).digest(input) {
        Ok(bytes) => { receive(output, bytes.as_ptr(), bytes.len()); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
