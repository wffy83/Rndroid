// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original base search configuration; its implicit constructor has no body.
pub struct BaseSearchConfig;
impl BaseSearchConfig {
    pub fn new() -> Self { Self }
    pub fn is_keyboard_sync_enabled(&self) -> bool { false }
}
