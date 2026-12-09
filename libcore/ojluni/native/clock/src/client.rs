// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Clock SDK lease; SystemClock.UTC is allocated only by the shared CoreOj owner.
mod abi;
use abi::ClockReference;
extern "C" { fn native_clock_system_utc() -> ClockReference; }
/// Lease of the original shared CoreOj Clock; this SDK holds no clock state or singleton.
pub struct Clock(ClockReference);
unsafe impl Send for Clock {}
unsafe impl Sync for Clock {}
impl Clock {
    /// Original Clock.systemUTC; it does not read wall time or create an APP-owned clock.
    pub fn system_utc() -> Self { Self(unsafe { native_clock_system_utc() }) }
}
impl Clone for Clock {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data); } Self(self.0) }
}
impl Drop for Clock { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } } }
