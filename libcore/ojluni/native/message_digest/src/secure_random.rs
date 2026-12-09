// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original SecureRandom() construction, with the Conscrypt SPI kept in its owner.
use native_application_abi::{Reference, SharedReference};
use crate::native_java_random;
use std::{ffi::c_void, sync::Arc};

struct SecureRandom {
    monitor: native_monitor_client::Monitor,
    spi: native_conscrypt::OpenSslRandom,
    _algorithm: &'static str,
    _provider: &'static str,
}
impl SecureRandom {
    fn next(&self, bits: u32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let bytes_count = (bits + 7) / 8;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(bytes_count as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        bytes.resize(bytes_count as usize, 0);
        // Only nextBytes is synchronized in Android. Allocate before entering
        // that SAME SecureRandom monitor and pack/shift after leaving it.
        {
            let _monitor = self.monitor.enter();
            self.spi.engine_next_bytes(&mut bytes).map_err(super::provider_failure)?;
        }
        let mut value = 0u32;
        for byte in bytes { value = (value << 8).wrapping_add(u32::from(byte)); }
        Ok((value >> (bytes_count * 8 - bits)) as i32)
    }
}
// API: C:java.security.SecureRandom#<init>()
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<SecureRandom>()); }
// API: C:java.security.SecureRandom#<init>()
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<SecureRandom>())); }

/// Original default constructor's selected Security→Conscrypt SPI allocation.
/// Random.super(0) calls SecureRandom.setSeed(0), whose original body returns immediately;
/// getDefaultPRNG(false,null) neither seeds nor calls engineNextBytes. Seeding
/// still belongs to the first actual SPI call, not this constructor.
/// # Safety
/// output is uninitialized storage for an owned capability released by its issuer operations.
// API: C:java.security.SecureRandom#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_secure_random_sdk_new(output: *mut SharedReference) -> *mut c_void {
    let spi = super::security::default_secure_random();
    let random = Arc::new(SecureRandom { monitor: native_monitor_client::Monitor::new(),
        spi, _algorithm: "SHA1PRNG", _provider: "AndroidOpenSSL" });
    output.write(unsafe { SharedReference::from_owned(Reference::from_class_parts(
        Arc::into_raw(random).cast(), retain, release, REFERENCE_CLASS.identity())) });
    std::ptr::null_mut()
}

/// Original inherited Random.nextInt on this actual SecureRandom instance.
/// # Safety
/// receiver is the live original constructor-issued same SecureRandom object.
// API: M:java.util.Random#nextInt(int)
#[no_mangle]
pub unsafe extern "C" fn native_secure_random_sdk_next_int(receiver: *const Reference,
    bound: i32, output: *mut i32) -> *mut c_void {
    let receiver = &*receiver;
    if !receiver.has_class(REFERENCE_CLASS.identity()) {
        return native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "NativeBoundary: SecureRandom original issuer mismatch"))
            .into_owned_handle();
    }
    let random = &*receiver.as_ptr().cast::<SecureRandom>();
    match native_java_random::next_int_with(bound, |bits| random.next(bits)) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
