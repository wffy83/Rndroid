// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/ParcelFileDescriptor.java
// Copyright (C) 2006 The Android Open Source Project

//! android.os.ParcelFileDescriptor.AutoCloseOutputStream, same Core FOS owner.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::{FileDescriptor, ParcelFileDescriptor};
use native_core_oj::native_file_output_stream::{Error, FileOutputStream};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

fn failure(error: Error) -> CallbackFailure {
    if matches!(&error, Error::ArrayLength) {
        return native_throwable_sdk::out_of_memory_failure();
    }
    if matches!(&error, Error::NullDescriptor) {
        return native_throwable_sdk::null_pointer_message(Some(
            &"fdObj == null".encode_utf16().collect::<Vec<_>>()));
    }
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
/// superclass / member / exact Core stream and canonical descriptor / stream retirement.
/// pfd / member / same PFD, no dup / stream retirement after explicit close responsibility.
/// The stream closes before PFD status/resource release, including failure paths.
/// Inherited FOS.finalize virtually dispatches this close even if PFD has other
/// holders. FinalizerDaemon timing becomes the last stream holder's releasing
/// thread. Its borrowed-FD constructor never opens the guard, so warn is empty.
pub struct AutoCloseOutputStream {
    superclass: FileOutputStream,
    pfd: Arc<ParcelFileDescriptor>,
}
impl AutoCloseOutputStream {
    /// Original super(pfd.getFileDescriptor()) followed by mPfd assignment.
    pub fn new(pfd: Arc<ParcelFileDescriptor>) -> Result<Arc<Self>, CallbackFailure> {
        #[cfg(native_framework_libcore)]
        let superclass = pfd.file_descriptor_ref().map(FileOutputStream::from_descriptor)
            .ok_or_else(|| failure(Error::NullDescriptor))?;
        #[cfg(not(native_framework_libcore))]
        let superclass = unsafe { FileOutputStream::borrowed_descriptor(pfd.file_descriptor()) }
            .map_err(failure)?;
        Ok(Arc::new(Self { superclass, pfd }))
    }
    /// Inherited write through the same original Core output stream.
    pub fn write(&self, bytes: &[u8]) -> Result<(), CallbackFailure> {
        self.superclass.write(bytes).map_err(failure)
    }
    /// Original superclass close followed by unconditional PFD close.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        let body = self.superclass.close().map_err(failure);
        self.pfd.close()?;
        body
    }
}
impl native_core_oj::native_buffered_output_stream::OutputStream for AutoCloseOutputStream {
    unsafe fn write_one(&self, value: i32) -> Result<(), CallbackFailure> {
        self.write(&[value as u8])
    }
    unsafe fn write_array(&self,
        bytes: Option<&native_core_oj::native_buffered_output_stream::ByteArray>,
        offset: i32, count: i32) -> Result<(), CallbackFailure> {
        native_core_oj::native_file_output_stream::write_array(
            self.superclass.as_raw(), bytes, offset, count)
    }
    unsafe fn flush(&self) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn close(&self) -> Result<(), CallbackFailure> { AutoCloseOutputStream::close(self) }
}
impl Drop for AutoCloseOutputStream {
    fn drop(&mut self) {
        let descriptor = self.superclass.file_descriptor();
        let standard = descriptor == FileDescriptor::standard(1).as_raw()
            || descriptor == FileDescriptor::standard(2).as_raw();
        // Original stdout/err exception uses canonical identity and inherited
        // no-op flush. It does not virtually close PFD while another holder lives.
        let result = if standard { Ok(()) } else { self.close() };
        if let Err(failure) = result { super::report_finalizer_failure(failure); }
        // Core's subsequent static Stream Drop is idempotent after super.close;
        // it independently preserves the same stdout/err exception.
    }
}
