// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FlingBlockCheck fields and its uptime-based unblock rule.
use std::cell::Cell;
#[derive(Default)]
pub(crate) struct FlingBlockCheck { blocked: Cell<bool>, block_time: Cell<i64> }
impl FlingBlockCheck {
    pub fn block_fling(&self) {
        self.blocked.set(true);
        self.block_time.set(native_system_clock_client::uptime_millis());
    }
    pub fn unblock_fling(&self) { self.blocked.set(false); self.block_time.set(0); }
    pub fn on_event(&self) {
        if native_system_clock_client::uptime_millis().wrapping_sub(self.block_time.get()) >= 200 {
            self.blocked.set(false);
        }
    }
    pub fn is_blocked(&self) -> bool { self.blocked.get() }
}
