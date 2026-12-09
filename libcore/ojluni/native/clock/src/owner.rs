// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.time.Clock.SystemClock.UTC in the original shared CoreOj artifact. Only the reached
//! systemUTC reference is provided; no Instant/offset-seed initialization or unused APIs run.
mod abi;
use abi::ClockReference;
use std::{ffi::c_void, sync::Arc};
use once_cell::sync::OnceCell;

enum Zone { Utc }
struct SystemClock { _zone: Zone }
static UTC: OnceCell<Arc<SystemClock>> = OnceCell::new();
// API: M:java.time.Clock#systemUTC()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<SystemClock>());
}
// API: M:java.time.Clock#systemUTC()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<SystemClock>()));
}
/// Returns one reference to the same immutable UTC singleton; dropping a lease does not
/// replace or destroy the class-static root. Clock.millis/instant consumers are not implemented.
/// # Safety
/// The result must be released once through its resident issuer operations.
// API: M:java.time.Clock#systemUTC()
#[no_mangle]
pub extern "C" fn native_clock_system_utc() -> ClockReference {
    let clock = UTC.get_or_init(|| Arc::new(SystemClock { _zone: Zone::Utc }));
    ClockReference { data: Arc::into_raw(Arc::clone(clock)).cast(), retain, release }
}
