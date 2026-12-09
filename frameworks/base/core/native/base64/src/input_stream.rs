// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.util.Base64InputStream.java, all declared fields and methods.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_android_util_base64::{
    bytes::Fault,
    data_exception::bad_data,
    stream::{copy_failure, null_input, Codec},
    ByteArray,
};
use crate::native_byte_array_storage::ByteArray as Array;
pub use native_core_oj::native_buffered_input_stream::InputStream;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, LazyLock, Mutex};
const BUFFER_SIZE: i32 = 2048;
static EMPTY: LazyLock<ByteArray> = LazyLock::new(|| {
    ByteArray::from_storage(Array::from_vec(Vec::new()).expect("zero-length original class array"))
});
struct Fields {
    coder: Codec,
    eof: bool,
    input_buffer: Option<ByteArray>,
    output_start: i32,
    output_end: i32,
}
/// Original unsynchronized stream; short Native field locks do not span calls.
/// Native calls serialize the same wrapped receiver/mapping and all array aliases
/// through a blocking primitive operation, and cannot form an IO-completion
/// dependency cycle via another alias. There are currently no product callers
/// of these new typed methods; the six original fixtures meet this condition.
/// This is not an equivalence claim for arbitrary Java racing array access.
/// - input / owned nullable same input / virtual read and close / final wrapper drop.
/// - coder / same original concrete coder / one processing state / final wrapper drop.
/// - input_buffer / same original byte[] / wrapped read argument / successful close or last loan.
/// - coder.output / same original byte[] / processed/read elements / final coder/array drop.
/// - EMPTY / original class byte[0] / final processing call / class lifetime.
pub struct Base64InputStream {
    input: Option<Arc<dyn InputStream>>,
    fields: Mutex<Fields>,
}
impl Base64InputStream {
    /// Original public constructor, decoding by default; null input is retained.
    pub fn new(input: Option<Arc<dyn InputStream>>, flags: i32) -> Result<Self, CallbackFailure> {
        Self::with_mode(input, flags, false)
    }
    /// Original hidden constructor and exact input/coder/output allocation order.
    pub fn with_mode(
        input: Option<Arc<dyn InputStream>>,
        flags: i32,
        encode: bool,
    ) -> Result<Self, CallbackFailure> {
        LazyLock::force(&EMPTY);
        let input_buffer = ByteArray::new(BUFFER_SIZE)?;
        let mut coder = Codec::new(flags, encode);
        let capacity = coder.max_output_size(BUFFER_SIZE);
        coder.fields_mut().output = Some(ByteArray::new(capacity)?);
        Ok(Self {
            input,
            fields: Mutex::new(Fields {
                coder,
                eof: false,
                input_buffer: Some(input_buffer),
                output_start: 0,
                output_end: 0,
            }),
        })
    }
    /// Original constant result, even after close.
    pub fn mark_supported(&self) -> bool {
        false
    }
    /// Original no-argument UnsupportedOperationException; no state is changed.
    pub fn mark(&self, _read_limit: i32) -> Result<(), CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
    /// Original no-argument UnsupportedOperationException.
    pub fn reset(&self) -> Result<(), CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
    /// Wrapped close precedes null publication. Failure preserves the old buffer.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        self.input
            .as_ref()
            .ok_or_else(|| null_input("void java.io.InputStream.close()"))?
            .close()?;
        let retired = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_buffer
            .take();
        drop(retired);
        Ok(())
    }
    /// Original buffered output count; never asks the wrapped input.
    pub fn available(&self) -> i32 {
        let fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.output_end.wrapping_sub(fields.output_start)
    }
    fn needs_refill(&self) -> bool {
        let fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.output_start >= fields.output_end
    }
    /// Original negative values are not clamped; compound assignment narrows to int.
    /// # Safety
    /// Meet the wrapped receiver's Native mapping/serialization contract for the
    /// whole call, including refill, and the same-array IO loan contract above.
    pub unsafe fn skip(&self, count: i64) -> Result<i64, CallbackFailure> {
        if self.needs_refill() {
            self.refill()?;
        }
        let mut fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.output_start >= fields.output_end {
            return Ok(0);
        }
        let count = count.min(i64::from(
            fields.output_end.wrapping_sub(fields.output_start),
        ));
        fields.output_start = fields.output_start.wrapping_add(count as i32);
        Ok(count)
    }
    /// Original unsigned byte read, with outputStart++ committed before array access.
    /// # Safety
    /// Meet the wrapped receiver's Native mapping/serialization contract for the
    /// whole call, including refill, and the same-array IO loan contract above.
    pub unsafe fn read_one(&self) -> Result<i32, CallbackFailure> {
        if self.needs_refill() {
            self.refill()?;
        }
        let (output, index) = {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.output_start >= fields.output_end {
                return Ok(-1);
            }
            let output = fields.coder.fields().output.clone();
            let index = fields.output_start;
            fields.output_start = fields.output_start.wrapping_add(1);
            (output, index)
        };
        let output = output.ok_or_else(|| Fault::NullRead.original())?;
        output
            .storage()
            .get(index)
            .map(i32::from)
            .map_err(|error| Fault::from(error).original())
    }
    /// Original ranged read; refill/EOF precede all caller-array checks.
    /// # Safety
    /// Meet the wrapped receiver's Native mapping/serialization contract for the
    /// whole call, including refill, and the same-array IO loan contract above.
    pub unsafe fn read_array(
        &self,
        target: Option<&Array>,
        offset: i32,
        length: i32,
    ) -> Result<i32, CallbackFailure> {
        if self.needs_refill() {
            self.refill()?;
        }
        let (output, start, count) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.output_start >= fields.output_end {
                return Ok(-1);
            }
            (
                fields.coder.fields().output.clone(),
                fields.output_start,
                length.min(fields.output_end.wrapping_sub(fields.output_start)),
            )
        };
        let output =
            output.ok_or_else(|| copy_failure(crate::native_byte_array_storage::CopyError::NullSource))?;
        let target = target.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"dst == null".encode_utf16().collect::<Vec<_>>(),
            ))
        })?;
        target
            .copy_from(offset, Some(output.storage()), start, count)
            .map_err(copy_failure)?;
        let mut fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.output_start = fields.output_start.wrapping_add(count);
        Ok(count)
    }
    unsafe fn refill(&self) -> Result<(), CallbackFailure> {
        let buffer = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.eof {
                return Ok(());
            }
            fields.input_buffer.clone()
        };
        let read = self
            .input
            .as_ref()
            .ok_or_else(|| null_input("int java.io.InputStream.read(byte[])"))?
            .read_all(buffer.as_ref().map(ByteArray::storage))?;
        drop(buffer);
        let result = {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (buffer, count, finish) = if read == -1 {
                fields.eof = true;
                (Some(EMPTY.clone()), 0, true)
            } else {
                (fields.input_buffer.clone(), read, false)
            };
            let result = fields.coder.process(buffer.as_ref(), 0, count, finish);
            if matches!(result, Ok(true)) {
                fields.output_end = fields.coder.fields().op;
                fields.output_start = 0;
            }
            result
        };
        if result.map_err(Fault::original)? {
            Ok(())
        } else {
            Err(bad_data())
        }
    }
}
impl InputStream for Base64InputStream {
    unsafe fn read(
        &self,
        target: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> Result<i32, CallbackFailure> {
        // Existing Core raw facet is for a private/native writable buffer only.
        // The same-array public path above never lowers a shared array to this pointer.
        if self.needs_refill() {
            self.refill()?;
        }
        let (output, start, count) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.output_start >= fields.output_end {
                return Ok(-1);
            }
            (
                fields.coder.fields().output.clone(),
                fields.output_start,
                count.min(fields.output_end.wrapping_sub(fields.output_start)),
            )
        };
        let output =
            output.ok_or_else(|| copy_failure(crate::native_byte_array_storage::CopyError::NullSource))?;
        if target.is_null() {
            return Err(native_throwable_sdk::null_pointer_message(Some(
                &"dst == null".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        if start < 0
            || count < 0
            || start > output.len()
            || count > output.len() - start
            || offset < 0
            || offset as usize > length
            || count as usize > length - offset as usize
        {
            return Err(copy_failure(crate::native_byte_array_storage::CopyError::Bounds {
                source: output.len(),
                source_position: start,
                target: length as i32,
                target_position: offset,
                count,
            }));
        }
        output.storage().with_bytes(|bytes| {
            std::ptr::copy(
                bytes.as_ptr().add(start as usize),
                target.add(offset as usize),
                count as usize,
            )
        });
        let mut fields = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.output_start = fields.output_start.wrapping_add(count);
        Ok(count)
    }
    unsafe fn read_one(&self) -> Result<i32, CallbackFailure> {
        Base64InputStream::read_one(self)
    }
    unsafe fn read_array(
        &self,
        bytes: Option<&Array>,
        offset: i32,
        count: i32,
    ) -> Result<i32, CallbackFailure> {
        Base64InputStream::read_array(self, bytes, offset, count)
    }
    unsafe fn skip(&self, count: i64) -> Result<i64, CallbackFailure> {
        Base64InputStream::skip(self, count)
    }
    fn available(&self) -> Result<i32, CallbackFailure> {
        Ok(Base64InputStream::available(self))
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        Base64InputStream::close(self)
    }
}
