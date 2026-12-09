// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/PackagePartitions.java
// Copyright (C) 2020 The Android Open Source Project

//! Shared PackagePartitions identity used by Package scanning and core OverlayConfig.

#[cfg(not(native_framework_libcore))]
extern crate self as native_package_partitions;

/// Android package partition type, in increasing specificity order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PartitionKind {
    /// `/system`.
    System,
    /// `/vendor`.
    Vendor,
    /// `/odm`.
    Odm,
    /// `/oem`.
    Oem,
    /// `/product`.
    Product,
    /// `/system_ext`.
    SystemExt,
}
