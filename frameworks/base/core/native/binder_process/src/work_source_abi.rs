// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! C layout shared by Binder's stateless clients and its single work-source owner.

#[repr(C)]
#[derive(Default)]
pub struct WorkSourceScope {
    pub binder_token: i64,
    pub previous_thread_uid: i32,
    pub propagated: u8,
}
