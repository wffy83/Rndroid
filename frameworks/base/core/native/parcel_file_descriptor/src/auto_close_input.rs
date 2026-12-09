// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PFD.AutoCloseInputStream superclass, EOF status check and finally close.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream as file_stream;

use super::{FileDescriptor, ParcelFileDescriptor};
use native_core_oj::native_file_input_stream::FileInputStream;
use file_stream::Error;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

fn failure(error: Error) -> CallbackFailure {
    if matches!(&error, Error::Allocation | Error::ArrayLength) {
        return native_throwable_sdk::out_of_memory_failure();
    }
    // These legacy typed FIS throw sites carry an actual producer outcome and
    // message, but no allocated exception lease. Preserve the explicit class
    // chosen by that producer; existing errno/policy leases are never replaced.
    if error.exception_readout().is_none() {
        if matches!(&error, Error::Read(value) if value.kind == 6 || value.kind == 7)
            || matches!(&error, Error::Skip(value) if value.kind == 2 || value.kind == 4) {
            let description = error.description();
            return native_throwable_sdk::io_message(description.message());
        }
        if matches!(&error, Error::Read(value) if value.kind == 4) {
            return native_throwable_sdk::null_pointer_message(None);
        }
    }
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
/// superclass / member / exact Core stream and shared FD / stream retirement.
/// pfd / member / same PFD and reliable status, no dup / stream retirement.
/// Explicit close closes the stream before the PFD, including failure paths.
/// The inherited FileInputStream finalizer also virtually dispatches this
/// close, including when another holder retains PFD. Its FinalizerDaemon timing
/// becomes the last stream holder's releasing thread. This exact borrowed-FD
/// superclass constructor never opens its guard; its warn is therefore empty.
pub struct AutoCloseInputStream { superclass: FileInputStream, pfd: Arc<ParcelFileDescriptor> }
impl AutoCloseInputStream {
    /// Original constructor calls super(pfd.getFileDescriptor()) before mPfd assignment.
    pub fn new(pfd: Arc<ParcelFileDescriptor>) -> Result<Arc<Self>, CallbackFailure> {
        #[cfg(native_framework_libcore)]
        let superclass = FileInputStream::from_descriptor(pfd.file_descriptor_ref()).map_err(failure)?;
        #[cfg(not(native_framework_libcore))]
        let superclass = unsafe { FileInputStream::from_borrowed_descriptor(pfd.file_descriptor()) }
            .map_err(failure)?;
        Ok(Arc::new(Self { superclass, pfd }))
    }
}
impl native_core_oj::native_buffered_input_stream::InputStream for AutoCloseInputStream {
    fn file_input_stream(&self) -> Option<native_core_oj::native_file_input_stream::FileInputStream> {
        native_core_oj::native_buffered_input_stream::InputStream::file_input_stream(&self.superclass)
    }
    unsafe fn read(&self, bytes: *mut u8, length: usize, offset: i32, count: i32)
        -> Result<i32, CallbackFailure> {
        let result = self.superclass.read_region(bytes, length, offset, count).map_err(|error| {
            if matches!(&error, Error::Read(value) if value.kind == 5) {
                return native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={length}; regionStart={offset}; regionLength={count}")
                        .encode_utf16().collect::<Vec<_>>()));
            }
            failure(error)
        })?;
        if result == -1 && self.pfd.can_detect_errors() { self.pfd.check_error()?; }
        Ok(result)
    }
    unsafe fn read_one(&self)->Result<i32,CallbackFailure>{
        let result=native_core_oj::native_file_input_stream::read_single_byte_with(
            |bytes|self.read_array(Some(bytes),0,1))?;
        if result == -1&&self.pfd.can_detect_errors(){self.pfd.check_error()?;}Ok(result)
    }
    unsafe fn read_array(&self,bytes:Option<&native_core_oj::native_buffered_input_stream::ByteArray>,
        offset:i32,count:i32)->Result<i32,CallbackFailure>{
        use native_core_oj::native_buffered_input_stream::InputStream;
        let result=InputStream::read_array(&self.superclass,bytes,offset,count)?;
        if result == -1&&self.pfd.can_detect_errors(){self.pfd.check_error()?;}Ok(result)
    }
    unsafe fn read_all(&self,bytes:Option<&native_core_oj::native_buffered_input_stream::ByteArray>)
        ->Result<i32,CallbackFailure>{
        // super.read(byte[]) dispatches the SAME receiver's read(byte[],off,len),
        // then this original override performs its own second EOF error check.
        let length=bytes.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to get length of null array".encode_utf16().collect::<Vec<_>>())))?.len();
        let result=self.read_array(bytes,0,length)?;
        if result == -1&&self.pfd.can_detect_errors(){self.pfd.check_error()?;}Ok(result)
    }
    fn available(&self) -> Result<i32, CallbackFailure> { self.superclass.available().map_err(failure) }
    unsafe fn skip(&self, count: i64) -> Result<i64, CallbackFailure> {
        #[cfg(native_framework_libcore)]
        if let Some(skipped) = self.superclass.try_seek_skip(count).map_err(failure)? {
            return Ok(skipped);
        }
        #[cfg(not(native_framework_libcore))]
        {
            let result = file_stream::native_file_input_stream_skip(self.superclass.as_raw(), count);
            if result.kind != 1 {
                return if result.kind == 0 { Ok(result.count) } else { Err(failure(Error::Skip(result))) };
            }
        }
        // Original super.skip on ESPIPE dispatches this receiver's read override,
        // so skipping through EOF must retain AutoCloseInputStream's error check.
        if count <= 0 { return Ok(0); }
        let bytes = native_core_oj::native_buffered_input_stream::ByteArray::new(
            count.min(2048) as i32).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut remaining = count;
        while remaining > 0 {
            let read = self.read_array(Some(&bytes), 0, remaining.min(i64::from(bytes.len())) as i32)?;
            if read < 0 { break; }
            remaining -= i64::from(read);
        }
        Ok(count - remaining)
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        let body = self.superclass.close().map_err(failure);
        // finally: PFD close replaces a pending superclass failure, not suppressed.
        self.pfd.close()?;
        body
    }
}
impl Drop for AutoCloseInputStream {
    fn drop(&mut self) {
        // Original FIS.finalize compares canonical FileDescriptor.in identity,
        // not the numeric fd. The same shared standard reference is borrowed
        // only for this comparison, and never becomes this stream's close duty.
        let close = self.superclass.borrowed_descriptor() != FileDescriptor::standard(0).as_raw();
        if close {
            if let Err(failure) = native_core_oj::native_buffered_input_stream::InputStream::close(self) {
                super::report_finalizer_failure(failure);
            }
        }
        // Core's subsequent static Stream Drop is idempotent after this super
        // close. The pfd member remains held throughout both close and report.
    }
}
