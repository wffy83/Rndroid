// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous formatting transport; algorithms remain at actual owners.
use native_array_map_data_abi::TextReceive;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Returns the original nullable text/failure through its synchronous UTF-16 loan.
/// # Safety
/// receive/context are live for this non-unwinding call.
pub unsafe fn return_text(
    value: Result<Option<Vec<u16>>, CallbackFailure>,
    context: *mut c_void,
    receive: TextReceive,
) -> *mut c_void {
    match value {
        Err(error) => error.into_owned_handle(),
        Ok(value) => receive(
            context,
            value.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            value.as_ref().map_or(0, Vec::len),
            value.is_some(),
        ),
    }
}
struct Units {
    value: Vec<u16>,
    allocation_failed: bool,
}
impl std::fmt::Write for Units {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.value.try_reserve(text.encode_utf16().count()).is_err() {
            self.allocation_failed = true;
            return Err(std::fmt::Error);
        }
        self.value.extend(text.encode_utf16());
        Ok(())
    }
}
/// Marshals an existing real class Display implementation to a fallible UTF-16
/// output loan; it does not provide a replacement class/number formatter.
/// # Safety
/// value's original owner and receive/context stay live through RETURN.
pub unsafe fn return_display(
    value: &impl std::fmt::Display,
    context: *mut c_void,
    receive: TextReceive,
) -> *mut c_void {
    let mut units = Units {
        value: Vec::new(),
        allocation_failed: false,
    };
    let result = std::fmt::write(&mut units, format_args!("{value}"));
    if units.allocation_failed {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if result.is_err() {
        return CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "native class Display rejected its output",
        ))
        .into_owned_handle();
    }
    return_text(Ok(Some(units.value)), context, receive)
}
/// Calls the existing shared Float.toString buffer API without a caller-side
/// float algorithm or an intermediate infallible Rust String allocation.
/// # Safety
/// Same synchronous receive/context loan as return_text.
pub unsafe fn return_float(value: f32, context: *mut c_void, receive: TextReceive) -> *mut c_void {
    extern "C" {
        fn native_float_sdk_to_string(bits: u32, output: *mut u8, capacity: usize) -> isize;
    }
    let mut bytes = [0_u8; 32];
    let n = native_float_sdk_to_string(value.to_bits(), bytes.as_mut_ptr(), bytes.len());
    if n <= 0 || n as usize > bytes.len() {
        return CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Float owner returned an invalid formatting span",
        ))
        .into_owned_handle();
    }
    let mut units = [0_u16; 32];
    for i in 0..n as usize {
        units[i] = u16::from(bytes[i]);
    }
    receive(context, units.as_ptr(), n as usize, true)
}
