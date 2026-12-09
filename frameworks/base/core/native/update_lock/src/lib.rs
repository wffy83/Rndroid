// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UpdateLock.java
// Copyright (C) 2012 The Android Open Source Project

//! Complete original android.os.UpdateLock and its IUpdateLock AIDL boundary.
//! Folded into the existing Framework owner; no update/OTA service is moved here.
pub mod interface;
mod update_lock;
pub use update_lock::UpdateLock;
