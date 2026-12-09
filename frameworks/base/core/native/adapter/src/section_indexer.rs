// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/SectionIndexer.java
//   Copyright (C) 2008 The Android Open Source Project

//! The original optional SectionIndexer facet of a ListAdapter.
use super::{AdapterItem, Result};
use std::sync::{Arc, Mutex};

pub(crate) type Sections = Arc<Mutex<Vec<Option<AdapterItem>>>>;

pub(crate) trait SectionIndexer: Send + Sync {
    fn sections(&self) -> Result<Option<Sections>>;
    fn position_for_section(&self, section: i32) -> Result<i32>;
    fn section_for_position(&self, position: i32) -> Result<i32>;
}
