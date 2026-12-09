// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AssertionError(Object)'s selected String argument lowering. The existing
//! original Error owner retains message/cause sentinel/trace and catch facts.
use super::ConstructorResult;
/// # Safety
/// Non-null input is one readable UTF16 String for this synchronous call; null
/// represents the original null Object argument (String.valueOf -> "null").
// API: C:java.lang.AssertionError#<init>(Object)
#[no_mangle]
pub unsafe extern "C" fn native_assertion_error_sdk_new_string(message:*const u16,length:usize)->ConstructorResult{
    if message.is_null(){return super::assertion_error_string(&[b'n' as u16,b'u' as u16,b'l' as u16,b'l' as u16]);}
    super::assertion_error_string(std::slice::from_raw_parts(message,length))
}
