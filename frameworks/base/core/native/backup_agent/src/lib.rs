// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/backup/BackupAgent.java
// Copyright (C) 2009 The Android Open Source Project

//! Original Framework BackupAgent application host and immutable bind request facts.
//!
//! Backup operation state and timeout authority stay in the services artifact.

pub mod app_host;
pub mod model;

pub use app_host::*;
pub use model::*;
