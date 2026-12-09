// Copyright (C) 2012 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/com/android/internal/util/LocalLog.java.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
use native_handler_runtime::CallbackFailure;
use crate::native_indenting_print_writer::IndentingPrintWriter;
use parking_lot::ReentrantMutex;
use std::{collections::VecDeque, sync::{Arc, Mutex}};

/// The original ProtoOutputStream operations used by dumpDebug. The actual proto
/// owner supplies encoding, tokens and errors; LocalLog owns no encoder or schema cache.
pub trait DebugProto {
    /// The actual ProtoOutputStream start token.
    type Token;
    /// Starts the supplied original enclosing field before taking the line gate.
    fn start(&mut self, field_id: i64) -> Result<Self::Token, CallbackFailure>;
    /// LocalLogProto.LINES: field 1, repeated string, including empty strings.
    fn write_line(&mut self, line: &[u16]) -> Result<(), CallbackFailure>;
    /// Ends the same token only after all lines succeed and the gate is released.
    fn end(&mut self, token: Self::Token) -> Result<(), CallbackFailure>;
}

/// The original twenty-line warning log, distinct from android.util.LocalLog.
///
/// Holding table:
/// - tag / owned nullable UTF-16 value / original Slog tag / log drop.
/// - lines / owned immutable UTF-16 values / FIFO diagnostics / eviction or log drop.
/// - gate / owner-private recursive exclusion / w and synchronous writer reentry / log drop.
/// A writer may reenter w/dump: short deque borrows end before every call and the
/// loop rereads size and the next line at the original position. No Java monitor,
/// String identity, process registry, thread or implicit owner backedge is retained.
pub struct LocalLog {
    tag: Option<Vec<u16>>,
    gate: ReentrantMutex<()>,
    lines: Mutex<VecDeque<Arc<Vec<u16>>>>,
}
impl LocalLog {
    /// Original constructor for the resident fixed UTF-8 tag consumers.
    pub fn new(tag: &str) -> Self {
        Self::with_tag(Some(&tag.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original nullable String tag, preserving all UTF-16 code units.
    pub fn with_tag(tag: Option<&[u16]>) -> Self {
        Self { tag: tag.map(<[u16]>::to_vec), gate: ReentrantMutex::new(()),
            lines: Mutex::new(VecDeque::with_capacity(20)) }
    }
    /// Resident UTF-8 spelling of the original warning operation.
    pub fn warning(&self, message: &str) -> Result<(), CallbackFailure> {
        self.w(Some(&message.encode_utf16().collect::<Vec<_>>()))
    }
    /// Original w(String): SYSTEM/WARN first, then twenty-line FIFO retention.
    pub fn w(&self, message: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let gate = self.gate.lock();
        native_log_println::println_buffer_nullable(native_log_println::LOG_ID_SYSTEM,
            native_log_println::WARN, self.tag.as_deref(), message)?;
        // println_native has checked null before any FIFO mutation.
        let message = Arc::new(message.unwrap().to_vec());
        let retired = {
            let mut lines = self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let retired = if lines.len() >= 20 { lines.pop_front() } else { None };
            lines.push_back(message);
            retired
        };
        drop(gate);
        drop(retired);
        Ok(())
    }
    /// Original text dump, including the empty fast path and optional indentation.
    pub fn dump(&self, writer: Option<&IndentingPrintWriter<'_>>, header: Option<&[u16]>)
        -> Result<bool, CallbackFailure> {
        let _gate = self.gate.lock();
        if self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            return Ok(false);
        }
        let writer = writer.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        if let Some(header) = header { writer.println(Some(header))?; writer.increase_indent()?; }
        let mut index = 0;
        loop {
            let line = self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned();
            let Some(line) = line else { break };
            writer.println(Some(&line))?;
            index += 1;
        }
        // Original method has no finally: a failed writer keeps the committed indentation.
        if header.is_some() { writer.decrease_indent()?; }
        Ok(true)
    }
    /// Original proto dump, with start outside and line writes inside the gate.
    pub fn dump_debug<P: DebugProto>(&self, proto: &mut P, field_id: i64)
        -> Result<(), CallbackFailure> {
        let token = proto.start(field_id)?;
        {
            let _gate = self.gate.lock();
            let mut index = 0;
            loop {
                let line = self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(index).cloned();
                let Some(line) = line else { break };
                proto.write_line(&line)?;
                index += 1;
            }
        }
        proto.end(token)
    }
}
