// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PrintWriter(Writer) with the actual selected FileWriter argument.
//! No BufferedWriter is inserted: that is only the OutputStream constructor.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use crate::native_file_writer::Error as WriteError;
use crate::native_file_writer_owner::FileWriter;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};

struct PrintWriter {
    out: Mutex<Option<Arc<FileWriter>>>,
    // Writer.lock retains the SAME FileWriter even after close sets out=null.
    lock: Arc<FileWriter>,
    trouble: AtomicBool,
}
impl PrintWriter {
    fn ensure_open(&self) -> Result<Arc<FileWriter>, CallbackFailure> {
        let out = self.out.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        out.ok_or_else(|| native_throwable_sdk::io_message(Some(
            &"Stream closed".to_utf16_vec())))
    }
    fn catch_io(&self, result: Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        match result {
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::IOException) => {
                self.trouble.store(true, Ordering::Relaxed);
                Ok(())
            },
            result => result,
        }
    }
    fn catch_write(&self, result: Result<(), WriteError>) -> Result<(), CallbackFailure> {
        match result {
            Err(original) if matches!(&original, WriteError::Stream(result)
                if result.kind == 1 && result.output.kind == 2) => {
                // Original InterruptedIOException precedes IOException in both
                // write(String) and newLine. The original Thread remains owner.
                let failure = native_thread_client::Thread::current().interrupt();
                if failure.payload.is_null() { Ok(()) }
                else { Err(CallbackFailure::new(InterruptFailure(failure))) }
            },
            Err(original) if original.is_io() => {
                self.trouble.store(true, Ordering::Relaxed);
                Ok(())
            },
            Err(original) => Err(crate::native_file_writer_owner::original_error(original)),
            Ok(()) => Ok(()),
        }
    }
    fn write(&self, units: &[u16]) -> Result<(), CallbackFailure> {
        let result = self.lock.with_object_lock(|| self.ensure_open().map(|out| out.write_units(units)));
        match result { Ok(result) => self.catch_write(result), Err(original) => self.catch_io(Err(original)) }
    }
    fn new_line(&self) -> Result<(), CallbackFailure> {
        let result = self.lock.with_object_lock(|| {
            let out = self.ensure_open()?;
            let separator = Separator(unsafe { crate::native_system_property_object_abi::native_system_line_separator() });
            if separator.0.reference.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
            let units = unsafe { std::slice::from_raw_parts(separator.0.units, separator.0.length) };
            // autoFlush is false in this actual Writer constructor.
            Ok(out.write_units(units))
        });
        match result { Ok(result) => self.catch_write(result), Err(original) => self.catch_io(Err(original)) }
    }
    fn println(&self, units: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.lock.with_object_lock(|| {
            self.write(units.unwrap_or(&[110, 117, 108, 108]))?;
            self.new_line()
        })
    }
    fn flush(&self) -> Result<(), CallbackFailure> {
        let result = self.lock.with_object_lock(|| self.ensure_open()?.flush()
            .map_err(crate::native_file_writer_owner::original_error));
        self.catch_io(result)
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        let result = self.lock.with_object_lock(|| {
            let out = self.out.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let Some(out) = out else { return Ok(()); };
            out.close().map_err(crate::native_file_writer_owner::original_error)?;
            // A failed close leaves the original field intact for the next call.
            let old = self.out.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(old);
            Ok(())
        });
        self.catch_io(result)
    }
}
struct Separator(crate::native_properties_abi::Value);
impl Drop for Separator {
    fn drop(&mut self) { unsafe {
        crate::native_properties_abi::native_properties_value_release(std::mem::replace(&mut self.0,
            crate::native_properties_abi::Value { units: std::ptr::null(), length: 0, reference: std::ptr::null() }));
    } }
}
struct InterruptFailure(native_thread_client::Failure);
unsafe impl Send for InterruptFailure {}
unsafe impl Sync for InterruptFailure {}
impl std::fmt::Debug for InterruptFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str("original Thread.interrupt failure") }
}
impl std::fmt::Display for InterruptFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Debug::fmt(self, out) }
}
impl std::error::Error for InterruptFailure {}
impl Drop for InterruptFailure {
    fn drop(&mut self) { if !self.0.payload.is_null() { unsafe {
        self.0.destroy.expect("original interrupt failure owner")(self.0.payload);
    } } }
}
// API: C:java.io.PrintWriter#<init>(java.io.Writer)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<PrintWriter>()); }
// API: C:java.io.PrintWriter#<init>(java.io.Writer)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<PrintWriter>())); }

/// # Safety
/// Input borrows an actual selected FileWriter API object through return; the
/// successful output transfers exactly one same-original PrintWriter reference.
// API: C:java.io.PrintWriter#<init>(java.io.Writer)
#[no_mangle]
pub unsafe extern "C" fn native_print_writer_sdk_from_file_writer(input: *const Reference,
    output: *mut Reference) -> *mut c_void {
    let result = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|input| crate::native_file_writer_owner::from_reference(input));
    match result {
        Ok(writer) => { output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(PrintWriter {
            out: Mutex::new(Some(writer.clone())), lock: writer, trouble: AtomicBool::new(false) })).cast(), retain, release ) });
            std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// # Safety
/// Receiver is live and producer-issued; nullable UTF-16 input is borrowed.
// API: M:java.io.PrintWriter#println(String)
#[no_mangle]
pub unsafe extern "C" fn native_print_writer_sdk_file_println(data: *const c_void,
    units: *const u16, length: usize) -> *mut c_void {
    let units = if units.is_null() { None } else { Some(std::slice::from_raw_parts(units, length)) };
    (*data.cast::<PrintWriter>()).println(units).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Receiver is one retained original PrintWriter of this allocating owner.
// API: M:java.io.PrintWriter#flush()
#[no_mangle]
pub unsafe extern "C" fn native_print_writer_sdk_file_flush(data: *const c_void) -> *mut c_void {
    (*data.cast::<PrintWriter>()).flush().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Receiver is one retained original PrintWriter of this allocating owner.
// API: M:java.io.PrintWriter#close()
#[no_mangle]
pub unsafe extern "C" fn native_print_writer_sdk_file_close(data: *const c_void) -> *mut c_void {
    (*data.cast::<PrintWriter>()).close().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
