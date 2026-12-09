// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MacAddressUtils byte conversion, shared in its original net-common owner.
#[cfg(target_os = "android")]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure;
/// Original requireNonNull, exact six-byte validation and unsigned big-endian accumulation.
pub fn long_addr_from_byte_addr(value:Option<&[u8]>)->Result<u64,CallbackFailure>{
    let value=value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if value.len()!=6{
        let mut message=native_core_oj::native_arrays::byte_array_text::to_string(Some(value));
        message.extend(" was not a valid MAC address".encode_utf16());
        return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
    }
    Ok(value.iter().fold(0_u64,|address,byte|(address<<8)+u64::from(*byte)))
}
