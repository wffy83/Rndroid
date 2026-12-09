// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/PackageWatchdog.java
// Copyright (C) 2018 The Android Open Source Project

//! Frozen Package-owned shutdown view implemented by the PackageWatchdog authority.

use crate::NativePackageWatchdog;

impl native_package_service::PackageWatchdogShutdownEndpoint for NativePackageWatchdog {
    fn ensure_ready(&self) -> Result<(), String> {
        NativePackageWatchdog::ensure_ready(self)
    }

    fn write_now(&self) -> Result<(), String> {
        NativePackageWatchdog::write_now(self)
    }
}
