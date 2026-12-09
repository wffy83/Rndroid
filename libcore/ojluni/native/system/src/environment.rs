// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System.getenv's constant-name consumer path. Android reads Libcore.os each time;
//! ForwardingOs contributes no hook/state here. Do not cache C environment values.

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_environment;

use std::ffi::CStr;
use std::os::raw::c_char;

#[repr(C)]
struct Outcome { code: i32, units: *mut u16, length: usize }
extern "C" {
    fn native_libcore_io_getenv(name: *const c_char) -> Outcome;
    fn native_libcore_io_environment_release(units: *mut u16);
}
/// Original string allocation failure stage; diagnostic production remains with the caller's
/// existing error boundary. Do not translate these outcomes into a missing environment value.
#[derive(Debug)]
pub struct Failure {
    /// 1: allocation; 2: more UTF-16 units than an original String can represent.
    pub code: i32,
    /// Required UTF-16 length, retained for the original allocation diagnostic.
    pub length: usize,
}
/// An owned original Linux string result, including unpaired UTF-16 surrogates and NUL units.
pub struct Value { units: *mut u16, length: usize }
impl Value {
    /// Borrow until this result is released to its original Linux owner.
    pub fn as_utf16(&self) -> &[u16] {
        unsafe { std::slice::from_raw_parts(self.units, self.length) }
    }
}
impl Drop for Value {
    fn drop(&mut self) { unsafe { native_libcore_io_environment_release(self.units); } }
}
/// Selected callers use non-null ASCII constant names. Other System.getenv name inputs are
/// not admitted by this interface; it is not a replacement for general UTF-16 name conversion.
pub fn get_constant(name: &'static CStr) -> Result<Option<Value>, Failure> {
    let result = unsafe { native_libcore_io_getenv(name.as_ptr()) };
    if result.code != 0 { return Err(Failure { code: result.code, length: result.length }); }
    Ok(if result.units.is_null() { None }
       else { Some(Value { units: result.units, length: result.length }) })
}
