// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ZygoteConnectionConstants.java
//   Copyright (C) 2007 The Android Open Source Project

//! Complete com.android.internal.os.ZygoteConnectionConstants.java: no reference fields,
//! initialization effects, GC or methods beyond the empty default constructor.
/// Original socket request timeout; no product override or additional grace period.
pub const CONNECTION_TIMEOUT_MILLIS: i32 = 1000;
/// Original constant is twenty seconds despite the old source comment saying thirty.
pub const WRAPPED_PID_TIMEOUT_MILLIS: i32 = 20000;
