// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Native owner of `com.android.internal.logging.InstanceIdSequence`.

use std::error::Error;
use std::ffi::c_int;
use std::fmt;
use std::sync::Mutex;

const INSTANCE_ID_MAX: i32 = 1 << 20;

extern "C" {
    fn RAND_bytes(buf: *mut u8, len: usize) -> c_int;
    fn ERR_get_error() -> u32;
    fn ERR_clear_error();
}

/// Failure to obtain random bytes from the platform's Conscrypt/BoringSSL source.
#[derive(Debug)]
pub struct RandomFailure {
    /// BoringSSL error-queue code at the original Conscrypt failure point.
    pub boring_ssl_error: u32,
}

impl fmt::Display for RandomFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "RAND_bytes failed while generating an InstanceId (BoringSSL error {})",
            self.boring_ssl_error
        )
    }
}

impl Error for RandomFailure {}

/// The retained, thread-safe sequence used by an original owner such as NMS.
pub struct InstanceIdSequence {
    max: i32,
    // SecureRandom.nextBytes is synchronized in Android libcore. Preserve that
    // per-instance call boundary while using its existing BoringSSL source.
    next_bytes: Mutex<()>,
}

impl InstanceIdSequence {
    /// Constructs the original inclusive [1, max] range, clipped to 20 bits.
    pub fn new(instance_id_max: i32) -> Self {
        Self {
            max: instance_id_max.clamp(1, INSTANCE_ID_MAX),
            next_bytes: Mutex::new(()),
        }
    }

    /// Returns the same range and `Random.nextInt(bound)` selection as AOSP.
    pub fn new_instance_id(&self) -> Result<i32, RandomFailure> {
        let mut candidate = self.next_31()?;
        let mask = self.max - 1;
        if (self.max & mask) == 0 {
            candidate = ((i64::from(self.max) * i64::from(candidate)) >> 31) as i32;
        } else {
            loop {
                let result = candidate % self.max;
                if candidate.wrapping_sub(result).wrapping_add(mask) >= 0 {
                    candidate = result;
                    break;
                }
                // Java Random.nextInt retries outside SecureRandom.nextBytes' monitor.
                candidate = self.next_31()?;
            }
        }
        Ok(candidate + 1)
    }

    fn next_31(&self) -> Result<i32, RandomFailure> {
        let _lock = self
            .next_bytes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut bytes = [0_u8; 4];
        // SAFETY: `bytes` is a valid writable 4-byte buffer for this call.
        if unsafe { RAND_bytes(bytes.as_mut_ptr(), bytes.len()) } <= 0 {
            // SAFETY: the error queue is thread-local in the same BoringSSL owner. Conscrypt's
            // throwExceptionFromBoringSSLError consumes its first code, then clears the queue.
            let boring_ssl_error = unsafe { ERR_get_error() };
            unsafe { ERR_clear_error() };
            return Err(RandomFailure { boring_ssl_error });
        }

        // SecureRandom.next(31) reads four RAND_bytes in big-endian order,
        // then shifts away the low bit.
        Ok((u32::from_be_bytes(bytes) >> 1) as i32)
    }
}

// API: C:com.android.internal.logging.InstanceIdSequence#<init>(int)
unsafe extern "C" fn retain_sdk(value: *const std::ffi::c_void) {
    std::sync::Arc::increment_strong_count(value.cast::<InstanceIdSequence>());
}
// API: C:com.android.internal.logging.InstanceIdSequence#<init>(int)
unsafe extern "C" fn release_sdk(value: *const std::ffi::c_void) {
    drop(std::sync::Arc::from_raw(value.cast::<InstanceIdSequence>()));
}
/// Original constructor with this tree's default AndroidOpenSSL/OpenSSLRandom.
/// The original empty SPI constructor neither seeds nor calls RAND_bytes. Both
/// later RAND state and this sequence's nextBytes monitor are the existing owner.
/// # Safety
/// output is a live synchronous constructor result slot.
// API: C:com.android.internal.logging.InstanceIdSequence#<init>(int)
#[no_mangle]
pub unsafe extern "C" fn native_instance_id_sequence_sdk_new(maximum: i32,
    output: *mut native_application_abi::SharedReference) {
    let owner = std::sync::Arc::new(InstanceIdSequence::new(maximum));
    let reference = native_application_abi::Reference::from_raw_parts(
        std::sync::Arc::into_raw(owner).cast(), retain_sdk, release_sdk);
    output.write(native_application_abi::SharedReference::from_owned(reference));
}
