// Copyright (C) 2019 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ProtoTracer/FrameProtoTracer's actual reached constructors, not start tracing.
use crate::dump_manager::{Dumpable, DumpManager};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_trace_buffer_client::TraceBuffer;
use std::{collections::VecDeque, ffi::c_void, sync::{atomic::AtomicBool, Arc, Mutex, Weak}};

// The real constructor initializes these empty original collections/flags.
// No synthetic proto entry or started Choreographer is installed here.
#[allow(dead_code)]
struct FrameState {
    pool: Mutex<VecDeque<Vec<u8>>>, traceables: Mutex<Vec<SharedReference>>,
    temporary_traceables: Mutex<Vec<SharedReference>>, enabled: AtomicBool,
    frame_scheduled: AtomicBool,
}
struct NanoProvider { _params: Weak<FrameState> }
struct DequeuedConsumer { _frame: Weak<FrameState> }
#[allow(dead_code)]
struct FrameProtoTracer { buffer: TraceBuffer, trace_file: FilePath, state: Arc<FrameState> }
/// The same allocating ProtoTracer registered with DumpManager by its constructor.
pub struct ProtoTracer { _context: InwardApplicationContext, _frame: FrameProtoTracer }
impl Dumpable for ProtoTracer {}
impl ProtoTracer {
    pub fn new(context: InwardApplicationContext, dump: &Arc<DumpManager>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        (|| {
            let state = Arc::new(FrameState { pool: Mutex::new(VecDeque::new()),
                traceables: Mutex::new(Vec::new()), temporary_traceables: Mutex::new(Vec::new()),
                enabled: AtomicBool::new(false), frame_scheduled: AtomicBool::new(false) });
            // Native inward edges retain the SAME params/frame identity weakly;
            // their separately supplied image lease protects final releases.
            // None of these virtual methods is invoked by the initial empty reset.
            let provider = reference(Arc::new(NanoProvider { _params: Arc::downgrade(&state) }));
            let dequeued = reference(Arc::new(DequeuedConsumer { _frame: Arc::downgrade(&state) }));
            let buffer = TraceBuffer::with_provider(1024 * 1024, &provider, &dequeued,
                context.source_binding().reference());
            // Original mTraceFile=params.getTraceFile() is AFTER buffer/reset.
            // File(File,String) remains in the original shared File owner.
            let path = native_context_sdk::Context::from_borrowed(source.as_abi())
                .files_directory_path().map_err(native_context_sdk::Error::into_callback_failure)?;
            let parent = FilePath::new(Some(&path)).map_err(file_failure)?;
            let trace_file = parent.child(Some(&"sysui_trace.pb".encode_utf16().collect::<Vec<_>>()))
                .map_err(file_failure)?;
            let value = Arc::new(Self { _context: context.clone(),
                _frame: FrameProtoTracer { buffer, trace_file, state } });
            let object: Arc<dyn Dumpable> = value.clone();
            // Original registerDumpable(this) uses this actual class's simple
            // name and the two-argument overload's CRITICAL default priority.
            dump.register_dumpable("ProtoTracer", object)?;
            Ok(value)
        })()
    }
}
fn reference<T>(object: Arc<T>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(object).cast(), retain::<T>, release::<T>) }
}
// API: C:com.android.internal.util.TraceBuffer#<init>(int,ProtoProvider,Consumer)
unsafe extern "C" fn retain<T>(data: *const c_void) { unsafe { Arc::increment_strong_count(data.cast::<T>()) }; }
// API: C:com.android.internal.util.TraceBuffer#<init>(int,ProtoProvider,Consumer)
unsafe extern "C" fn release<T>(data: *const c_void) { drop(unsafe { Arc::from_raw(data.cast::<T>()) }); }
pub(crate) fn file_failure(error: native_file_path_client::PathError) -> CallbackFailure {
    match native_file_path_client::OperationError::from(error).into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
