// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original OutputStream virtual calls actually used by Base64OutputStream.
//! The declaration has no buffer, close gate, descriptor, policy or Filter state.
#[cfg(native_framework_libcore)]
use crate::native_file_output_stream_abi;
pub use crate::native_byte_array_storage::ByteArray;
use native_handler_runtime::CallbackFailure;

/// Same original output receiver; primitive loans end before each virtual call.
/// This declaration does not assert that an arbitrary receiver can cross OS threads.
/// A consumer that transfers one must require its actual owner's Send/Sync proof.
pub trait OutputStream {
    /// Original write(int) override.
    /// # Safety
    /// Keep the actual receiver and every mapping/array alias serialized under
    /// its Native contract; no alias operation may block this IO's completion.
    unsafe fn write_one(&self, value: i32) -> Result<(), CallbackFailure>;
    /// Original write(byte[],off,len), receiving the actual fixed array alias.
    /// # Safety
    /// Same receiver/array contract as write_one. No primitive pointer escapes.
    unsafe fn write_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> Result<(), CallbackFailure>;
    /// Original one-array overload reads length before its virtual ranged call.
    /// # Safety
    /// Same conditions as the dispatched write_array, for the whole call.
    unsafe fn write_all(&self, bytes: Option<&ByteArray>) -> Result<(), CallbackFailure> {
        let length = bytes
            .ok_or_else(|| {
                native_throwable_sdk::null_pointer_message(Some(
                    &"Attempt to get length of null array"
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            })?
            .len();
        self.write_array(bytes, 0, length)
    }
    /// Original virtual flush.
    /// # Safety
    /// Preserve the actual receiver's Native conditions through any buffered IO.
    unsafe fn flush(&self) -> Result<(), CallbackFailure>;
    /// Original virtual close, with catch/finally chosen only by its actual caller.
    /// # Safety
    /// Preserve those conditions through final writes and all failure/close paths.
    unsafe fn close(&self) -> Result<(), CallbackFailure>;
}
fn output_failure(error: native_file_output_stream_abi::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
#[cfg(not(native_framework_libcore))]
impl OutputStream for native_file_output_stream_client::FileOutputStream {
    unsafe fn write_one(&self, value: i32) -> Result<(), CallbackFailure> {
        let bytes = ByteArray::new(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        bytes.with_bytes_mut(|bytes| bytes[0] = value as u8);
        self.write_array(Some(&bytes), 0, 1)
    }
    unsafe fn write_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> Result<(), CallbackFailure> {
        crate::native_core_oj::native_file_output_stream::write_array(self.as_raw(), bytes, offset, count)
    }
    unsafe fn flush(&self) -> Result<(), CallbackFailure> {
        Ok(())
    }
    unsafe fn close(&self) -> Result<(), CallbackFailure> {
        native_file_output_stream_client::FileOutputStream::close(self).map_err(output_failure)
    }
}
impl OutputStream for crate::native_core_oj::native_byte_array_output_stream::ByteArrayOutputStream {
    unsafe fn write_one(&self, value: i32) -> Result<(), CallbackFailure> {
        self.write(value)
    }
    unsafe fn write_array(
        &self,
        bytes: Option<&ByteArray>,
        offset: i32,
        count: i32,
    ) -> Result<(), CallbackFailure> {
        crate::native_core_oj::native_byte_array_output_stream::ByteArrayOutputStream::write_array(
            self, bytes, offset, count,
        )
    }
    unsafe fn flush(&self) -> Result<(), CallbackFailure> {
        self.flush()
    }
    unsafe fn close(&self) -> Result<(), CallbackFailure> {
        self.close()
    }
}
// The owner-side handle denotes the same FOS instance as the SDK-facing handle;
// both variants dispatch the identical original implementation and descriptor.
impl OutputStream for crate::native_core_oj::native_file_output_stream::FileOutputStream {
    unsafe fn write_one(&self, value: i32) -> Result<(), CallbackFailure> {
        self.write(&[value as u8]).map_err(output_failure)
    }
    unsafe fn write_array(&self, bytes: Option<&ByteArray>, offset: i32, count: i32)
        -> Result<(), CallbackFailure> {
        crate::native_core_oj::native_file_output_stream::write_array(self.as_raw(), bytes, offset, count)
    }
    unsafe fn flush(&self) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn close(&self) -> Result<(), CallbackFailure> {
        crate::native_core_oj::native_file_output_stream::FileOutputStream::close(self).map_err(output_failure)
    }
}
