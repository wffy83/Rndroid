// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Scalar projection of one original JobInfo. Contains no references or authority.
#![allow(missing_docs)]

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Fields {
    pub id: i32,
    pub constraints: i32,
    pub preferred_constraints: i32,
    pub trigger_update_delay: i64,
    pub trigger_max_delay: i64,
    pub download_bytes: i64,
    pub upload_bytes: i64,
    pub minimum_chunk_bytes: i64,
    pub min_latency: i64,
    pub max_delay: i64,
    pub periodic: bool,
    pub persisted: bool,
    pub interval: i64,
    pub flex: i64,
    pub initial_backoff: i64,
    pub backoff_policy: i32,
    pub early_constraint: bool,
    pub late_constraint: bool,
    pub bias: i32,
    pub priority: i32,
    pub flags: i32,
}
impl Fields {
    pub fn new(id: i32) -> Self {
        Self {
            id,
            constraints: 0,
            preferred_constraints: 0,
            trigger_update_delay: -1,
            trigger_max_delay: -1,
            download_bytes: -1,
            upload_bytes: -1,
            minimum_chunk_bytes: -1,
            min_latency: 0,
            max_delay: 0,
            periodic: false,
            persisted: false,
            interval: 0,
            flex: 0,
            initial_backoff: 30_000,
            backoff_policy: 1,
            early_constraint: false,
            late_constraint: false,
            bias: 0,
            priority: 300,
            flags: 0,
        }
    }
}
