// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/inputmethod/ImeTracing.java
// Copyright (C) 2020 The Android Open Source Project

//! The original shared ImeTracing class. Client/server selection, availability,
//! enabled updates and the dump monitor belong to this one class allocation.
//! No IMMS state, Runtime registry or client-local enabled cache is created.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod client_impl;
mod server_impl;
use client_impl::ClientImpl;
use server_impl::ServerImpl;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

static INSTANCE: Mutex<Option<Arc<ImeTracing>>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(false);

enum Implementation { Client(ClientImpl), Server(ServerImpl) }

/// The original actual IMM.dumpDebug virtual operation. The implementer retains
/// that IMM and any escaping original Root/View/image references throughout the
/// call, and reads the same original fields on their permitted calling threads.
pub trait ClientDump {
    /// No alternative dump state or serialization is supplied by ImeTracing.
    fn dump_debug(&self, proto: &mut crate::native_proto_output::Output,
        ic_proto: Option<&[u8]>) -> Result<(), CallbackFailure>;
}

/// Original ImeTracing.ServiceDumper, implemented by the same allocating IMS.
/// An enabled dump reads its actual live state; a missing body is not an empty dump.
pub trait ServiceDumper {
    /// Original IMS dumpToProto on its synchronous calling owner.
    fn dump_to_proto(&self, proto: &mut crate::native_proto_output::Output,
        ic_proto: Option<&[u8]>) -> Result<(), CallbackFailure>;
}

/// One original client/server ImeTracing instance, with the superclass fields.
pub struct ImeTracing {
    available: bool,
    pub(in crate::native_ime_tracing) dump_in_progress: AtomicBool,
    pub(in crate::native_ime_tracing) dump_in_progress_lock: Monitor,
    implementation: Implementation,
}

/// Original getInstance: short class-field access is not a construction lock.
/// Concurrent calls may construct and publish independently, as in the source.
pub fn get_instance() -> Result<Arc<ImeTracing>, CallbackFailure> {
    let current = INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if let Some(current) = current { return Ok(current); }
    // isSystemProcess is evaluated before either new expression. Superclass
    // availability precedes derived constructor fields and the client query.
    let system = crate::native_activity_thread_package_manager::is_system();
    let available = crate::native_input_method_manager_global_invoker::is_ime_trace_available()?;
    let dump_in_progress_lock = Monitor::new();
    let implementation = if system { Implementation::Server(ServerImpl::new()?) }
        else { Implementation::Client(ClientImpl::new()?) };
    let instance = Arc::new(ImeTracing { available, dump_in_progress: AtomicBool::new(false),
        dump_in_progress_lock, implementation });
    let previous = INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(instance);
    drop(previous);
    // The original return reads sInstance, rather than necessarily returning
    // the instance constructed by this call after a concurrent later publish.
    Ok(INSTANCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref().expect("published original ImeTracing instance").clone())
}

impl ImeTracing {
    /// Same original class flag; not a service round-trip or availability gate.
    pub fn is_enabled(&self) -> bool { ENABLED.load(Ordering::Relaxed) }
    /// Original final superclass snapshot, not a second live service query.
    pub fn is_available(&self) -> bool { self.available }
    /// Original Binder client callback also writes this exact class flag.
    pub fn set_enabled(&self, enabled: bool) { set_enabled(enabled); }

    /// Original ClientImpl operation; ServerImpl intentionally has an empty
    /// implementation of triggerClientDump in AOSP, not a synthesized dump.
    pub fn trigger_client_dump(&self, where_: Option<&[u16]>,
        imm: Option<&dyn ClientDump>, ic_proto: Option<&[u8]>)
        -> Result<(), CallbackFailure> {
        match &self.implementation {
            Implementation::Client(client) => client.trigger_client_dump(self, where_, imm, ic_proto),
            Implementation::Server(_) => Ok(()),
        }
    }

    /// Same original manager-service trigger. ClientImpl is intentionally empty.
    pub fn trigger_manager_service_dump(&self, where_: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        match &self.implementation {
            Implementation::Server(server) => server.trigger_manager_service_dump(self, where_),
            Implementation::Client(_) => Ok(()),
        }
    }

    /// Original ClientImpl triggerServiceDump, sharing the same dump monitor
    /// and finally flag as triggerClientDump. ServerImpl's method is empty in AOSP.
    pub fn trigger_service_dump(&self, where_: Option<&[u16]>,
        dumper: Option<&dyn ServiceDumper>, ic_proto: Option<&[u8]>)
        -> Result<(), CallbackFailure> {
        match &self.implementation {
            Implementation::Client(client) => client.trigger_service_dump(self, where_, dumper, ic_proto),
            Implementation::Server(_) => Ok(()),
        }
    }

    pub(in crate::native_ime_tracing) fn send_to_service(&self, bytes: Option<&[u8]>, source: i32,
        where_: Option<&[u16]>) -> Result<(), CallbackFailure> {
        crate::native_input_method_manager_global_invoker::start_proto_dump(bytes, source, where_, |failure| {
            let readout = native_throwable_sdk::borrowed_readout(&failure)
                .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
            // Same owned failure covers the original Throwable printer through
            // log success or its own failure. There is no formatted rethrow.
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                &"imeTracing".to_utf16_vec(),
                &"Exception while sending ime-related dump to server".to_utf16_vec(),
                readout) }.map(|_| ())
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
        })
    }
}

pub(in crate::native_ime_tracing) fn set_enabled(enabled: bool) { ENABLED.store(enabled, Ordering::Relaxed); }

/// The original finally assignment is outside mDumpInProgressLock. The guard
/// preserves it on normal return and every original dump/encode/IPC/log failure.
pub(in crate::native_ime_tracing) struct DumpCompletion<'a>(pub(in crate::native_ime_tracing) &'a ImeTracing);
impl Drop for DumpCompletion<'_> {
    fn drop(&mut self) { self.0.dump_in_progress.store(false, Ordering::Relaxed); }
}
