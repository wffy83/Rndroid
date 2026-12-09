// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder caller identity used by Power and its in-process clients.

pub const PER_USER_RANGE: u32 = 100_000;
pub const SYSTEM_UID: u32 = 1_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Caller {
    pub uid: u32,
    pub pid: i32,
    pub package_name: Option<String>,
}

impl Caller {
    pub fn app_id(&self) -> u32 {
        self.uid % PER_USER_RANGE
    }
}
