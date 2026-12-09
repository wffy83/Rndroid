// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/tare/Scribe.java
// Copyright (C) 2021 The Android Open Source Project

//! Scribe constructor, before any load/write. IRS owns this subobject and supplies its
//! own lock/parent on operations; it must not be exposed as an independent authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_tare_service::analyst::Analyst;
use native_framework::native_atomic_file::AtomicFile;
use native_file_path_client::FilePath;
use std::sync::Arc;
debug_flag!(debug_enabled, b"TARE-Scribe\0", crate::native_tare_service::service::debug_enabled());

pub(crate) struct Scribe {
    pub analyst: Arc<Analyst>,
    pub state_file: AtomicFile,
    pub last_reclamation_time: i64,
    pub last_stock_recalculation_time: i64,
    pub satiated_consumption_limit: i64,
    pub remaining_consumable_cakes: i64,
}
impl Scribe {
    pub fn new(analyst: Arc<Analyst>) -> crate::native_tare_service::Result<Self> {
        let _ = debug_enabled();
        Self::with_data_dir(analyst, native_framework::native_environment_root::data_system_directory()?)
    }
    fn with_data_dir(analyst: Arc<Analyst>, data_dir: FilePath) -> crate::native_tare_service::Result<Self> {
        let tare_dir = data_dir.child(Some(&"tare".to_utf16_vec()))?;
        // AOSP ignores mkdirs' boolean, not thrown failures. No fallback directory or
        // eager read/recovery of state.xml is performed by this constructor.
        let _ = tare_dir.mkdirs()?;
        let state_file = AtomicFile::with_commit_tag(
            tare_dir.child(Some(&"state.xml".to_utf16_vec()))?,
            "tare".into())?;
        Ok(Self { analyst, state_file, last_reclamation_time: 0,
            last_stock_recalculation_time: 0, satiated_consumption_limit: 0,
            remaining_consumable_cakes: 0 })
    }
}
