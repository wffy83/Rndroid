// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original frameworks/base/core/java/android/util/{Dumpable,DumpableContainer}.java.
//! Only the two interfaces live here. The original component owns its dumpables,
//! registration state, execution thread and output; this crate keeps no registry.

mod dumpable;
mod dumpable_container;

pub use dumpable::Dumpable;
#[cfg(not(native_framework_libcore))]
pub use dumpable_container::DumpableContainer;
