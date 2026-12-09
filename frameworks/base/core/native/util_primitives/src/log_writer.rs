// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/LogWriter.java
//   Copyright (C) 2011 The Android Open Source Project

//! Complete android.util.LogWriter.java.
//! Holding table: tag / immutable member / nullable original UTF-16 string / final drop;
//! builder / owned UTF-16 character storage / pending line / flush or final drop. The short
//! Rust data lock is not a Java monitor; it never spans liblog or payload destruction.
//! Builder snapshots protect bytes only during the synchronous call; deletion rereads the
//! live builder after return, matching Java. close flushes but does not invalidate the writer.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
/// Original character-buffered logger, without implicit flush/close on final drop.
pub struct LogWriter {
    priority: i32,
    tag: Option<Arc<Vec<u16>>>,
    buffer: i32,
    builder: Mutex<Vec<u16>>,
}
impl LogWriter {
    /// Original two-argument constructor selects LOG_ID_MAIN.
    pub fn new(priority: i32, tag: Option<Arc<Vec<u16>>>) -> Result<Self, CallbackFailure> {
        Self::with_buffer(priority, tag, 0)
    }
    /// Original builder initializer allocates capacity 128 before constructor field assignments.
    pub fn with_buffer(
        priority: i32,
        tag: Option<Arc<Vec<u16>>>,
        buffer: i32,
    ) -> Result<Self, CallbackFailure> {
        let mut builder = Vec::new();
        builder
            .try_reserve_exact(128)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(Self {
            priority,
            tag,
            buffer,
            builder: Mutex::new(builder),
        })
    }
    /// Original close only flushes; subsequent writes are legal.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        self.flush_builder()
    }
    /// Original flush preserves an empty buffer without emitting an empty record.
    pub fn flush(&self) -> Result<(), CallbackFailure> {
        self.flush_builder()
    }
    /// Original loop: no eager validation, negative/zero count reads no array; each successful
    /// character/flush commits before a later null/index/backend failure.
    pub fn write(
        &self,
        chars: Option<&[u16]>,
        offset: i32,
        count: i32,
    ) -> Result<(), CallbackFailure> {
        for i in 0..count {
            let chars = chars.ok_or_else(|| {
                native_throwable_sdk::null_pointer_message(Some(
                    &"Attempt to read from null array"
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            })?;
            let at = offset.wrapping_add(i);
            let ch = chars.get(at as usize).copied().ok_or_else(|| {
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={}; index={at}", chars.len())
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))
            })?;
            if ch == 10 {
                self.flush_builder()?;
            } else {
                let allocation = {
                    let mut builder = self
                        .builder
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    builder.try_reserve(1).map(|()| builder.push(ch))
                };
                allocation.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            }
        }
        Ok(())
    }
    fn flush_builder(&self) -> Result<(), CallbackFailure> {
        let text = {
            let builder = self
                .builder
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if builder.is_empty() {
                return Ok(());
            }
            let mut text = Vec::new();
            let allocation = text.try_reserve_exact(builder.len());
            match allocation {
                Ok(()) => {
                    text.extend_from_slice(&builder);
                    Ok(text)
                }
                Err(error) => Err(error),
            }
        }
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        native_log_println::println_buffer_nullable(
            self.buffer,
            self.priority,
            self.tag.as_deref().map(Vec::as_slice),
            Some(&text),
        )?;
        self.builder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        Ok(())
    }
}
