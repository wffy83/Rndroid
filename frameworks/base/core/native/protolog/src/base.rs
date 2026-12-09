// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseProtoLogImpl fields and its selected log receiver. The class is
//! shared Framework state; Shell's subclass and enum objects remain in its APK.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_trace_buffer_owner::TraceBuffer;
use std::{collections::BTreeMap, sync::{atomic::{AtomicBool, Ordering}, Mutex}};

pub(crate) struct ViewerConfig {
    // Original ProtoLogViewerConfigReader.mLogMessageMap starts null, not an
    // eagerly parsed viewer file. Its load commands are not initialization work.
    _messages: Mutex<Option<BTreeMap<i32, Vec<u16>>>>,
}
impl ViewerConfig {
    pub(crate) fn new() -> Self { Self { _messages: Mutex::new(None) } }
}

#[allow(dead_code)] // Original command/proto fields are not selected startup APIs.
pub(crate) struct BaseProtoLogImpl {
    log_file: Vec<u16>,
    viewer_config_filename: Vec<u16>,
    buffer: TraceBuffer,
    viewer_config: ViewerConfig,
    per_chunk_size: i32,
    proto_enabled: AtomicBool,
    proto_enabled_lock_free: AtomicBool,
    proto_enabled_lock: Monitor,
}
impl BaseProtoLogImpl {
    pub(crate) fn new(log_file: Vec<u16>, viewer_config_filename: Vec<u16>,
        capacity: i32, viewer_config: ViewerConfig, per_chunk_size: i32) -> Self {
        // The caller's new File/viewer reader precede Base field initialization;
        // its monitor precedes the constructor body's new TraceBuffer.
        let proto_enabled_lock = Monitor::new();
        let buffer = TraceBuffer::new(capacity);
        Self { log_file, viewer_config_filename, buffer, viewer_config, per_chunk_size,
            proto_enabled: AtomicBool::new(false),
            proto_enabled_lock_free: AtomicBool::new(false), proto_enabled_lock }
    }
    pub(crate) fn is_proto_enabled(&self) -> bool {
        self.proto_enabled_lock_free.load(Ordering::SeqCst)
    }
    pub(crate) fn log_proto_if_enabled(&self, log_to_proto: bool) -> Result<(), CallbackFailure> {
        if log_to_proto && self.is_proto_enabled() {
            return Err(unpaired("ProtoLog enabled logToProto receiver is not paired"));
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)] // Original log receiver's group gates/tag and value arguments.
    pub(crate) fn log_strings(&self, log_to_proto: bool, log_to_logcat: bool,
        tag: &[u16], priority: i32, hash: i32, format: Option<&[u16]>,
        args: &[Option<&[u16]>]) -> Result<(), CallbackFailure> {
        // Positive proto logging is an unpaired owner branch, never a fabricated
        // disabled group or successful write to a different/private TraceBuffer.
        self.log_proto_if_enabled(log_to_proto)?;
        if !log_to_logcat { return Ok(()); }
        let format = format.ok_or_else(|| unpaired(
            "ProtoLogViewerConfigReader.getViewerString receiver is not paired"))?;
        let message = match crate::native_text_utils_layout_direction::format_simple_strings(format, args) {
            Ok(message) => message,
            Err(failure) => {
                // This selected TextUtils formatter declares concrete Runtime
                // throw sites. Unknown native errors do not enter catch(Exception).
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .filter(|readout| readout.operations.runtime_exception)
                    .ok_or_else(|| failure.clone())?;
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::SYSTEM, 5,
                    &"ProtoLog".to_utf16_vec(),
                    &"Invalid ProtoLog format string.".to_utf16_vec(), readout) }
                    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                let mut unknown: Vec<u16> = format!("UNKNOWN MESSAGE ({hash})").to_utf16_vec();
                for arg in args {
                    unknown.push(u16::from(b' '));
                    match arg { Some(value) => unknown.extend_from_slice(value),
                        None => unknown.extend("null".encode_utf16()) }
                }
                unknown
            },
        };
        // Slog's String overload is one liblog record, not Throwable printlns
        // and not a new logger. Original fields/group evaluation happened above.
        native_log_println::println_buffer(crate::native_log_output::SYSTEM, priority, tag, &message);
        Ok(())
    }
}
pub(crate) fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
