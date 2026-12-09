// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl.class: the single physical class monitor used by its two preference caches.
//! Business maps stay in their original ContextImpl/SharedPreferences cache owners.
use native_monitor_client::{Guard, Monitor};
use once_cell::sync::Lazy;

static CLASS: Lazy<Monitor> = Lazy::new(Monitor::new);

/// Acquires the original recursive class monitor. This crate must be a shared Rust dylib,
/// never an rlib copied into the Context producer or the cache's C facade.
pub fn enter() -> Guard<'static> { CLASS.enter() }
