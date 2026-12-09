// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Process-shared `UUID.randomUUID().toString().getBytes()` for the reached
//! DisplayHashController constructor. Android's default Charset is UTF-8.

use std::ffi::{c_int, c_ulong};
#[path = "random_error.rs"]
mod random_error;
pub use random_error::RandomUuidError;

extern "C" {
    fn RAND_bytes(output: *mut u8, length: usize) -> c_int;
    fn ERR_get_error() -> u32;
}

const HEX: &[u8; 16] = b"0123456789abcdef";

fn uuid_string_bytes(random: [u8; 16]) -> [u8; 36] {
    let mut output = [0u8; 36];
    let mut index = 0;
    for (byte_index, byte) in random.iter().enumerate() {
        if matches!(byte_index, 4 | 6 | 8 | 10) {
            output[index] = b'-';
            index += 1;
        }
        output[index] = HEX[(byte >> 4) as usize];
        output[index + 1] = HEX[(byte & 0x0f) as usize];
        index += 2;
    }
    output
}

/// Original UUID.randomUUID with Java string formatting and UTF-8 encoding.
pub fn random_uuid_v4_string_bytes() -> Result<[u8; 36], RandomUuidError> {
    let mut random = [0u8; 16];
    if unsafe { RAND_bytes(random.as_mut_ptr(), random.len()) } != 1 {
        // Preserve the error from the same calling thread and BoringSSL queue.
        return Err(RandomUuidError(unsafe { ERR_get_error() } as c_ulong));
    }
    random[6] = (random[6] & 0x0f) | 0x40;
    random[8] = (random[8] & 0x3f) | 0x80;
    Ok(uuid_string_bytes(random))
}

/// Writes the 36 UTF-8 bytes of a newly generated type-4 UUID.
///
/// The input buffer must have space for 36 bytes. On RNG failure, no output is
/// written and `boring_ssl_error` receives Conscrypt's error-queue value.
///
/// # Safety
/// Both pointers must be non-null and valid for their documented write sizes.
// API: M:java.util.UUID#randomUUID()
#[no_mangle]
pub unsafe extern "C" fn native_uuid_random_v4_string_bytes(
    output: *mut u8,
    boring_ssl_error: *mut c_ulong,
) -> bool {
    match random_uuid_v4_string_bytes() {
        Ok(uuid) => {
            unsafe { std::ptr::copy_nonoverlapping(uuid.as_ptr(), output, uuid.len()) };
            true
        }
        Err(error) => {
            unsafe { *boring_ssl_error = error.0 };
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::uuid_string_bytes;

    #[test]
    fn uuid_to_string_uses_java_byte_order_and_lowercase_hex() {
        assert_eq!(
            &uuid_string_bytes([
                0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0x4c, 0xde, 0x8f, 0x01, 0x23, 0x45, 0x67, 0x89,
                0xab, 0xcd,
            ]),
            b"01234567-89ab-4cde-8f01-23456789abcd",
        );
    }
}
