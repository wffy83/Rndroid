// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.icu.platform.AndroidDataFiles: real System environment inputs, original order.
use native_system_environment as system;
use std::{collections::TryReserveError, ffi::CStr};

/// Propagates original environment and path construction failures, never a default data path.
#[derive(Debug)]
pub enum Error {
    /// Original System/Os string construction failure.
    Environment(system::Failure),
    /// Unable to allocate a module path or the joined data path.
    Allocation(TryReserveError),
    /// Original string construction cannot represent this many UTF-16 units.
    StringLength(usize),
}
const NULL: &[u16] = &[110,117,108,108];
const ETC_ICU: &[u16] = &[47,101,116,99,47,105,99,117,47];

fn reserve(path: &mut Vec<u16>, length: usize) -> Result<(), Error> {
    if length > i32::MAX as usize { return Err(Error::StringLength(length)); }
    path.try_reserve_exact(length).map_err(Error::Allocation)
}

fn module_path(name: &'static [u8]) -> Result<Vec<u16>, Error> {
    let name = CStr::from_bytes_with_nul(name).expect("original environment constant");
    let value = system::get_constant(name).map_err(Error::Environment)?;
    let root = value.as_ref().map_or(NULL, |value| value.as_utf16());
    let mut path = Vec::new();
    reserve(&mut path, root.len() + ETC_ICU.len())?;
    path.extend_from_slice(root);
    path.extend_from_slice(ETC_ICU);
    Ok(path)
}

/// generateIcuDataPath: construct the TZDATA module path completely before reading I18N,
/// then join with ':'. Null becomes "null", empty remains empty; no trimming/normalization
/// until the ICUBinary caller applies its own original path-splitting rules.
pub fn generate_icu_data_path() -> Result<Vec<u16>, Error> {
    let timezone = module_path(b"ANDROID_TZDATA_ROOT\0")?;
    let i18n = module_path(b"ANDROID_I18N_ROOT\0")?;
    let mut result = Vec::new();
    reserve(&mut result, timezone.len() + 1 + i18n.len())?;
    result.extend_from_slice(&timezone);
    result.push(b':' as u16);
    result.extend_from_slice(&i18n);
    Ok(result)
}
