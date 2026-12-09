// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ImeTracingClientImpl constructor and client dump operation.
use crate::native_ime_tracing::{ClientDump, DumpCompletion, ImeTracing, ServiceDumper};
use native_handler_runtime::CallbackFailure;
use std::sync::atomic::Ordering;

pub(in crate::native_ime_tracing) struct ClientImpl;
impl ClientImpl {
    pub(in crate::native_ime_tracing) fn new() -> Result<Self, CallbackFailure> {
        // Derived constructor samples enabled after superclass availability.
        crate::native_ime_tracing::set_enabled(crate::native_input_method_manager_global_invoker::is_ime_trace_enabled()?);
        Ok(Self)
    }

    pub(in crate::native_ime_tracing) fn trigger_client_dump(&self, tracing: &ImeTracing,
        where_: Option<&[u16]>, imm: Option<&dyn ClientDump>, ic_proto: Option<&[u8]>)
        -> Result<(), CallbackFailure> {
        if !tracing.is_enabled() || !tracing.is_available() { return Ok(()); }
        {
            let _monitor = tracing.dump_in_progress_lock.enter();
            if tracing.dump_in_progress.load(Ordering::Relaxed) { return Ok(()); }
            tracing.dump_in_progress.store(true, Ordering::Relaxed);
        }
        let _finally = DumpCompletion(tracing);
        let mut proto = crate::native_proto_output::Output::new().map_err(CallbackFailure::new)?;
        // Original dereference follows stream construction, inside try/finally.
        let imm = imm.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        imm.dump_debug(&mut proto, ic_proto)?;
        let bytes = proto.bytes().map_err(CallbackFailure::new)?;
        tracing.send_to_service(Some(&bytes), 0, where_)
    }

    pub(in crate::native_ime_tracing) fn trigger_service_dump(&self, tracing: &ImeTracing,
        where_: Option<&[u16]>, dumper: Option<&dyn ServiceDumper>, ic_proto: Option<&[u8]>)
        -> Result<(), CallbackFailure> {
        if !tracing.is_enabled() || !tracing.is_available() { return Ok(()); }
        {
            let _monitor = tracing.dump_in_progress_lock.enter();
            if tracing.dump_in_progress.load(Ordering::Relaxed) { return Ok(()); }
            tracing.dump_in_progress.store(true, Ordering::Relaxed);
        }
        let _finally = DumpCompletion(tracing);
        let mut proto = crate::native_proto_output::Output::new().map_err(CallbackFailure::new)?;
        dumper.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dump_to_proto(&mut proto, ic_proto)?;
        let bytes = proto.bytes().map_err(CallbackFailure::new)?;
        tracing.send_to_service(Some(&bytes), 1, where_)
    }
}
