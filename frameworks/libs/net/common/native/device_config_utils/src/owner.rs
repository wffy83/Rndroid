// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceConfigUtils.sModuleVersion volatile field. No resolver, package or property
//! cache is added; concurrent original misses are allowed to resolve independently.
use std::sync::atomic::{AtomicI64, Ordering};
static MODULE_VERSION: AtomicI64 = AtomicI64::new(-1);

/// Reads the one original process-wide volatile field.
pub fn module_version() -> i64 {
    MODULE_VERSION.load(Ordering::SeqCst)
}
/// Stores the result of the original successful PackageManager resolution, even if negative.
pub fn set_module_version(value: i64) {
    MODULE_VERSION.store(value, Ordering::SeqCst);
}
