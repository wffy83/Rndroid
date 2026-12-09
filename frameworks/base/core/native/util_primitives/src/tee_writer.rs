// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android/util/TeeWriter.java, all declared members. This subclass uses the
//! existing Core Writer base/defaults and forwards to the actual Writer objects.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_print_writer::writer::{CharArray, WriteResult, Writer, WriterBase};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Fixed original Writer[] handle. W may be a concrete Writer or the existing
/// Writer trait object, including Send/Sync only when the actual receivers allow it.
/// Clones retain the SAME array and replacements remain visible to later visits.
/// - entries / owned original array slots / original Writer references / replace or last array drop.
pub struct WriterArray<W: Writer + ?Sized = dyn Writer> {
    entries: Arc<Mutex<Vec<Option<Arc<W>>>>>,
}
impl<W: Writer + ?Sized> Clone for WriterArray<W> {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
        }
    }
}
impl<W: Writer + ?Sized> WriterArray<W> {
    /// Takes the actual producer-issued fixed array. Elements are not copied
    /// into new Writer objects, and a null entry is retained for constructor validation.
    pub fn from_vec(entries: Vec<Option<Arc<W>>>) -> Result<Self, CallbackFailure> {
        if entries.len() > i32::MAX as usize {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        Ok(Self {
            entries: Arc::new(Mutex::new(entries)),
        })
    }
    fn length(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }
    fn get(&self, index: usize) -> Option<Arc<W>> {
        // Every caller uses the fixed original array length captured by foreach.
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)[index]
            .clone()
    }
    /// Original alias-visible slot assignment. Any retired Writer releases outside
    /// the array guard; null is valid after TeeWriter's constructor has returned.
    pub fn set(&self, index: i32, mut writer: Option<Arc<W>>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut entries = self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if index < 0 || index as usize >= entries.len() {
                Err(entries.len())
            } else {
                Ok(std::mem::replace(
                    &mut entries[index as usize],
                    writer.take(),
                ))
            }
        };
        match retired {
            Ok(retired) => {
                drop(retired);
                Ok(())
            }
            Err(length) => Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(
                    &format!("length={length}; index={index}")
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ),
            )),
        }
    }
}

/// The original TeeWriter receiver. Its three overrides add no operation lock,
/// close flag, buffering, catch, or finally-close of later Writers after failure.
/// - base / owned original Writer superclass / this monitor and inherited writeBuffer / final drop.
/// - writers / original final Writer[] member / live forwarding receivers / final drop.
pub struct TeeWriter<W: Writer + ?Sized = dyn Writer> {
    base: WriterBase,
    writers: WriterArray<W>,
}
impl<W: Writer + ?Sized> TeeWriter<W> {
    /// Original varargs constructor: super(), array length, each requireNonNull,
    /// then store the SAME array. No array/element copies or eager close occur.
    pub fn new(writers: Option<WriterArray<W>>) -> Result<Self, CallbackFailure> {
        let base = WriterBase::new();
        let writers = writers.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"Attempt to get length of null array"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))
        })?;
        for index in 0..writers.length() {
            let writer = writers.get(index);
            drop(writer.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        }
        Ok(Self { base, writers })
    }
}
impl<W: Writer + ?Sized> Writer for TeeWriter<W> {
    fn writer_base(&self) -> &WriterBase {
        &self.base
    }
    fn write_chars(&self, chars: Option<&CharArray>, off: i32, len: i32) -> WriteResult {
        for index in 0..self.writers.length() {
            let writer = self
                .writers
                .get(index)
                .ok_or_else(|| null_method("void java.io.Writer.write(char[], int, int)"))?;
            writer.write_chars(chars, off, len)?;
        }
        Ok(())
    }
    fn flush(&self) -> WriteResult {
        for index in 0..self.writers.length() {
            let writer = self
                .writers
                .get(index)
                .ok_or_else(|| null_method("void java.io.Writer.flush()"))?;
            writer.flush()?;
        }
        Ok(())
    }
    fn close(&self) -> WriteResult {
        for index in 0..self.writers.length() {
            let writer = self
                .writers
                .get(index)
                .ok_or_else(|| null_method("void java.io.Writer.close()"))?;
            writer.close()?;
        }
        Ok(())
    }
}
fn null_method(method: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &format!("Attempt to invoke virtual method '{method}' on a null object reference")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
