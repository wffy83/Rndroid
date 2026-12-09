// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/AppCompatCallbacks.java
// Copyright (C) 2019 The Android Open Source Project

//! Original AppCompatCallbacks fields. Compatibility retains this particular installed object;
//! replacement does not mutate an older delegate already selected by an in-flight query.
use crate::native_change_reporter::ChangeReporter;
use crate::native_compatibility;
use std::sync::Arc;
struct Callbacks { disabled: Vec<i64>, reporter: ChangeReporter }
impl Callbacks {
    fn report(&self, change: i64, state: i32) {
        extern "C" { fn getuid() -> u32; }
        self.reporter.report(unsafe { getuid() } as i32, change, state);
    }
}
impl native_compatibility::Callbacks for Callbacks {
    fn is_change_enabled(&self, change: i64) -> bool {
        let enabled = self.disabled.binary_search(&change).is_err();
        self.report(change, if enabled { 1 } else { 2 });
        enabled
    }

    fn report_unconditional_change(&self, change: i64) {
        self.report(change, 3);
    }
}

/// Installs AppCompatCallbacks at the original application binding point.
pub fn install_app_compat_callbacks(disabled: &[i64]) {
    let mut disabled = disabled.to_vec();
    disabled.sort_unstable();
    native_compatibility::set_delegate(Arc::new(Callbacks {
        disabled,
        reporter: ChangeReporter::new(1),
    }));
}
