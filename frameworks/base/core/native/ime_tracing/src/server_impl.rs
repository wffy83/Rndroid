// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/inputmethod/ImeTracing.java
// Copyright (C) 2020 The Android Open Source Project

//! ImeTracingServerImpl's original system-process instance. The base constructor's
//! service-availability snapshot and shared enabled field remain in ImeTracing.

use crate::native_ime_tracing::ImeTracing;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_trace_buffer_owner::TraceBuffer;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

const BUFFER_CAPACITY: i32 = 4096 * 1024;

/// The original three independently allocated buffers and File fields. Construction
/// does not enable tracing, create a file, or invoke an IMMS dump.
pub(in crate::native_ime_tracing) struct ServerImpl {
    _buffer_clients: TraceBuffer,
    _trace_file_clients: PathBuf,
    _buffer_ims: TraceBuffer,
    _trace_file_ims: PathBuf,
    _buffer_imms: TraceBuffer,
    _trace_file_imms: PathBuf,
    _enabled_lock: Monitor,
}

impl ServerImpl {
    /// Called only after the common base availability/dump-monitor initialization.
    pub(in crate::native_ime_tracing) fn new() -> Result<Self, CallbackFailure> {
        // Derived field initializers run before the constructor body. Each original
        // File allocation follows its buffer; these constant paths require no I/O.
        let enabled_lock = Monitor::new();
        let buffer_clients = TraceBuffer::new(BUFFER_CAPACITY);
        let trace_file_clients = PathBuf::from("/data/misc/wmtrace/ime_trace_clients.winscope");
        let buffer_ims = TraceBuffer::new(BUFFER_CAPACITY);
        let trace_file_ims = PathBuf::from("/data/misc/wmtrace/ime_trace_service.winscope");
        let buffer_imms = TraceBuffer::new(BUFFER_CAPACITY);
        let trace_file_imms = PathBuf::from("/data/misc/wmtrace/ime_trace_managerservice.winscope");
        Ok(Self {
            _buffer_clients: buffer_clients,
            _trace_file_clients: trace_file_clients,
            _buffer_ims: buffer_ims,
            _trace_file_ims: trace_file_ims,
            _buffer_imms: buffer_imms,
            _trace_file_imms: trace_file_imms,
            _enabled_lock: enabled_lock,
        })
    }

    pub(in crate::native_ime_tracing) fn trigger_manager_service_dump(
        &self, tracing: &ImeTracing, where_: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        // Original order differs from addToBuffer: enabled is queried first.
        if !tracing.is_enabled() || !tracing.is_available() { return Ok(()); }
        {
            let _guard = tracing.dump_in_progress_lock.enter();
            if tracing.dump_in_progress.load(Ordering::Relaxed) { return Ok(()); }
            tracing.dump_in_progress.store(true, Ordering::Relaxed);
        }
        let result = tracing.send_to_service(None, 2, where_);
        // Original finally writes this same field outside mDumpInProgressLock, also
        // when transport/logging throws. Do not hold the monitor across Binder calls.
        tracing.dump_in_progress.store(false, Ordering::Relaxed);
        result
    }
}
