// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HandlerThread internal class, compiled once into the Framework artifact.
//! Platform subclass hooks/private helpers stay Rust within that artifact, not public SDK C.

#[cfg(not(native_framework_libcore))]
extern crate self as native_handler_thread_internal;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_runtime_owner;

pub use native_handler_runtime::*;
use crate::native_process_priority::set_current_thread_priority;
use std::{fmt, io, sync::{Arc, Mutex, MutexGuard}, thread};
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
include!("thread.rs");
mod thread_sdk;
