// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Process.java
// Copyright (C) 2006 The Android Open Source Project

//! Direct crate calls into the shared Process owner; no Rust-to-Rust C seam or state copy.
pub use crate::native_process_name::{set_arg_v0, my_process_name};
