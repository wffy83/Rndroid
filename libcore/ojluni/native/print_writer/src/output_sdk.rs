// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless selected PrintWriter String APIs on the actual supplied object.
//! This SDK does not construct a stream or acquire an independent writer root.
#[cfg(native_framework_libcore)]
use crate::native_file_writer::SdkFileWriter;
#[cfg(not(native_framework_libcore))]
use native_file_writer_client::SdkFileWriter;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData};
/// Owned original PrintWriter from its actual FileWriter argument. File/encoder
/// state and all PrintWriter monitor/error policy remain in the shared CoreOj.
#[derive(Clone)]
pub struct FilePrintWriter(native_application_abi::SharedReference);
impl FilePrintWriter {
    /// Original PrintWriter(Writer), evaluated after FileWriter construction.
    pub fn new(writer: &SdkFileWriter) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let original = unsafe { native_print_writer_sdk_from_file_writer(writer.as_reference(), output.as_mut_ptr()) };
        if original.is_null() { Ok(Self(unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
    }
    /// Original same-object println(String), with its IOException absorption.
    pub fn println(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        check(unsafe { native_print_writer_sdk_file_println(self.0.as_ptr(),
            value.map_or(std::ptr::null(), <[u16]>::as_ptr), value.map_or(0, <[u16]>::len)) })
    }
    /// Original same-object flush, not FD.sync or a new writer.
    pub fn flush(&self) -> Result<(), CallbackFailure> { check(unsafe { native_print_writer_sdk_file_flush(self.0.as_ptr()) }) }
    /// Original close; merely dropping a reference does not invoke this API.
    pub fn close(&self) -> Result<(), CallbackFailure> { check(unsafe { native_print_writer_sdk_file_close(self.0.as_ptr()) }) }
}
fn check(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
extern "C" {
    fn native_print_writer_sdk_from_file_writer(input: *const native_application_abi::Reference,
        output: *mut native_application_abi::Reference) -> *mut c_void;
    fn native_print_writer_sdk_file_println(data: *const c_void, units: *const u16, length: usize) -> *mut c_void;
    fn native_print_writer_sdk_file_flush(data: *const c_void) -> *mut c_void;
    fn native_print_writer_sdk_file_close(data: *const c_void) -> *mut c_void;
}
/// Original StringWriter→PrintWriter→Throwable.printStackTrace→pw.toString catch sequence.
/// Returns the actual PrintWriter's inherited Object string, not the buffered stack text.
pub fn print_stack_and_to_string(original: &CallbackFailure) -> Result<Vec<u16>, CallbackFailure> {
    extern "C" { fn native_print_writer_sdk_stack_and_to_string(
        original: native_throwable_print_abi::BorrowedException, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void; }
    // API: M:java.lang.Throwable#printStackTrace(java.io.PrintWriter), M:java.lang.Object#toString()
    unsafe extern "C" fn receive(output: *mut c_void, units: *const u16, length: usize) -> bool {
        let result = &mut *output.cast::<Vec<u16>>();
        if result.try_reserve_exact(length).is_err() { return false; }
        if length != 0 { result.extend_from_slice(std::slice::from_raw_parts(units, length)); }
        true
    }
    let readout = native_throwable_sdk::borrowed_readout(original).ok_or_else(|| original.clone())?;
    let mut output = Vec::new();
    let failure = unsafe { native_print_writer_sdk_stack_and_to_string(readout,
        (&mut output as *mut Vec<u16>).cast(), receive) };
    if failure.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_print_writer_sdk_output_text(writer: *const c_void, units: *const u16,
        length: usize, newline: bool) -> *mut c_void;
}
/// Synchronous original PrintWriter argument. There is no Clone or owning Drop.
pub struct PrintWriter<'a> { object: *const c_void, _call: PhantomData<&'a c_void> }
impl PrintWriter<'_> {
    /// # Safety
    /// Same CoreOj-issued output-backed PrintWriter argument. Its original owner
    /// is held by the caller for this complete synchronous projection lifetime.
    pub unsafe fn from_borrowed(object: *const c_void) -> Self {
        Self { object, _call: PhantomData }
    }
    /// Original print(String), with null rendered as "null" by PrintWriter.
    pub fn print(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> { self.text(value, false) }
    /// Original println(String) on the same object lock and autoFlush field.
    pub fn println(&self, value: Option<&[u16]>) -> Result<(), CallbackFailure> { self.text(value, true) }
    /// Borrowed argument representation; never a layout of an APP-owned writer.
    pub fn as_object(&self) -> *const c_void { self.object }
    fn text(&self, value: Option<&[u16]>, newline: bool) -> Result<(), CallbackFailure> {
        let (units, length) = value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        let original = unsafe { native_print_writer_sdk_output_text(self.object, units, length, newline) };
        if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
    }
}
