// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.util.Base64OutputStream.java, all declared members and inherited flush.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_android_util_base64::{
    bytes::Fault,
    data_exception::bad_data,
    stream::{null_input, Codec},
    ByteArray, NO_CLOSE,
};
use crate::native_byte_array_storage::ByteArray as Array;
pub use native_core_oj::native_buffered_output_stream::OutputStream;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, LazyLock, Mutex};
static EMPTY: LazyLock<ByteArray> = LazyLock::new(|| {
    ByteArray::from_storage(Array::from_vec(Vec::new()).expect("zero-length original class array"))
});
struct Fields {
    coder: Codec,
    buffer: Option<ByteArray>,
    position: i32,
}
/// Same original stream; no closed flag, descriptor, policy or Filter registry.
/// Native IO calls serialize the wrapped receiver/mapping and every alias of
/// the actual array through a blocking primitive operation; no alias access
/// may be a prerequisite for that IO to complete. No new typed product caller
/// exists yet; the original single-threaded fixtures satisfy this condition.
/// This restriction does not claim arbitrary Java array-race equivalence.
/// - output / owned nullable original stream / write, inherited flush and close / final wrapper drop.
/// - coder / original concrete coder / incremental transform state / final wrapper drop.
/// - coder.output / same original byte[] / escaped virtual write argument / replacement or last loan.
/// - buffer / original lazy byte[1024] / scalar write buffering / final wrapper/array drop.
/// - EMPTY / original class byte[0] / final process argument / class lifetime.
pub struct Base64OutputStream {
    output: Option<Arc<dyn OutputStream>>,
    flags: i32,
    fields: Mutex<Fields>,
}
impl Base64OutputStream {
    /// Original public constructor, encoding by default; accepts a null output.
    pub fn new(output: Option<Arc<dyn OutputStream>>, flags: i32) -> Self {
        Self::with_mode(output, flags, true)
    }
    /// Original hidden constructor; coder.output stays null until internalWrite.
    pub fn with_mode(output: Option<Arc<dyn OutputStream>>, flags: i32, encode: bool) -> Self {
        LazyLock::force(&EMPTY);
        Self {
            output,
            flags,
            fields: Mutex::new(Fields {
                coder: Codec::new(flags, encode),
                buffer: None,
                position: 0,
            }),
        }
    }
    /// Original lazy allocation, full-buffer write, then bpos++ before store.
    /// # Safety
    /// Keep the wrapped receiver/mapping and array aliases valid and serialized
    /// for the entire original call, including reentry and any buffered write.
    pub unsafe fn write_one(&self, value: i32) -> Result<(), CallbackFailure> {
        let missing = self
            .fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .buffer
            .is_none();
        if missing {
            let buffer = ByteArray::new(1024)?;
            let retired = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .buffer
                .replace(buffer);
            drop(retired);
        }
        let full = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields
                .buffer
                .as_ref()
                .is_some_and(|buffer| fields.position >= buffer.len())
        };
        if full {
            let (buffer, position) = {
                let fields = self
                    .fields
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.buffer.clone(), fields.position)
            };
            self.internal_write(buffer.as_ref(), 0, position, false)?;
            self.fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .position = 0;
        }
        let (buffer, position) = {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let buffer = fields.buffer.clone();
            let position = fields.position;
            fields.position = fields.position.wrapping_add(1);
            (buffer, position)
        };
        buffer
            .ok_or_else(|| Fault::NullWrite.original())?
            .set(position, value as u8)
    }
    unsafe fn flush_buffer(&self) -> Result<(), CallbackFailure> {
        let pending = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.position <= 0 {
                return Ok(());
            }
            (fields.buffer.clone(), fields.position)
        };
        self.internal_write(pending.0.as_ref(), 0, pending.1, false)?;
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .position = 0;
        Ok(())
    }
    /// Original len<=0 fast return precedes flushing, null and range access.
    /// # Safety
    /// Keep the wrapped receiver/mapping and array aliases valid and serialized
    /// for the entire original call, including reentry and any buffered write.
    pub unsafe fn write_array(
        &self,
        bytes: Option<&Array>,
        offset: i32,
        length: i32,
    ) -> Result<(), CallbackFailure> {
        if length <= 0 {
            return Ok(());
        }
        self.flush_buffer()?;
        let bytes = bytes.cloned().map(ByteArray::from_storage);
        self.internal_write(bytes.as_ref(), offset, length, false)
    }
    /// Inherited FilterOutputStream.flush only flushes out; it does NOT run
    /// flushBuffer or finish the codec's tail.
    /// # Safety
    /// Preserve the wrapped receiver's Native access conditions through its flush.
    pub unsafe fn flush(&self) -> Result<(), CallbackFailure> {
        self.output
            .as_ref()
            .ok_or_else(|| null_input("void java.io.OutputStream.flush()"))?
            .flush()
    }
    /// Original two IOException-only catches, retaining both original roots.
    /// A non-IOException failure exits at that exact point, including before close.
    /// # Safety
    /// Preserve all wrapped IO/mapping and same-array loan conditions through
    /// final writes and the selected close/flush, even on the failure paths.
    pub unsafe fn close(&self) -> Result<(), CallbackFailure> {
        let mut thrown = None;
        let finish = self
            .flush_buffer()
            .and_then(|()| self.internal_write(Some(&EMPTY), 0, 0, true));
        match finish {
            Err(error) if is_io(&error) => thrown = Some(error),
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        let close = if self.flags & NO_CLOSE == 0 {
            self.output
                .as_ref()
                .ok_or_else(|| null_input("void java.io.OutputStream.close()"))?
                .close()
        } else {
            self.flush()
        };
        match close {
            Err(error) if is_io(&error) => {
                if let Some(primary) = thrown.as_ref() {
                    // is_io proved a real canonical Throwable readout, not a
                    // diagnostic class name; addSuppressed transfers a same-root lease.
                    let primary = native_throwable_sdk::borrowed_readout(primary)
                        .expect("IOException catch requires canonical readout");
                    let suppressed = native_throwable_sdk::retained_cause(&error)
                        .expect("IOException catch retains its original root");
                    unsafe {
                        native_throwable_sdk::add_suppressed(primary, suppressed)?;
                    }
                } else {
                    thrown = Some(error)
                }
            }
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        match thrown {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
    unsafe fn internal_write(
        &self,
        input: Option<&ByteArray>,
        offset: i32,
        length: i32,
        finish: bool,
    ) -> Result<(), CallbackFailure> {
        let required = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let required = fields.coder.max_output_size(length);
            if fields
                .coder
                .fields()
                .output
                .as_ref()
                .is_none_or(|output| output.len() < required)
            {
                Some(required)
            } else {
                None
            }
        };
        if let Some(required) = required {
            let output = ByteArray::new(required)?;
            let retired = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .coder
                .fields_mut()
                .output
                .replace(output);
            drop(retired);
        }
        let processed = {
            let mut fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.coder.process(input, offset, length, finish)
        };
        if !processed.map_err(Fault::original)? {
            return Err(bad_data());
        }
        let (output, count) = {
            let fields = self
                .fields
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                fields.coder.fields().output.clone(),
                fields.coder.fields().op,
            )
        };
        self.output
            .as_ref()
            .ok_or_else(|| null_input("void java.io.OutputStream.write(byte[], int, int)"))?
            .write_array(output.as_ref().map(ByteArray::storage), 0, count)
    }
}
fn is_io(error: &CallbackFailure) -> bool {
    native_throwable_sdk::has_catch_membership(
        error,
        native_throwable_sdk::CatchMembership::IOException,
    )
}
impl OutputStream for Base64OutputStream {
    unsafe fn write_one(&self, value: i32) -> Result<(), CallbackFailure> {
        Base64OutputStream::write_one(self, value)
    }
    unsafe fn write_array(
        &self,
        bytes: Option<&Array>,
        offset: i32,
        count: i32,
    ) -> Result<(), CallbackFailure> {
        Base64OutputStream::write_array(self, bytes, offset, count)
    }
    unsafe fn flush(&self) -> Result<(), CallbackFailure> {
        Base64OutputStream::flush(self)
    }
    unsafe fn close(&self) -> Result<(), CallbackFailure> {
        Base64OutputStream::close(self)
    }
}
