// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original InitializationChecker conditions, evaluated at each original caller.
//! This is not a readiness bit or an APP copy of ActivityThread's bound fields.

/// Original test, user and process-name initialization predicate.
pub struct InitializationChecker {
    instrumentation_test: bool,
}
impl InitializationChecker {
    /// Constructs this original owner object without evaluating unrelated lazy providers.
    pub fn new(instrumentation_test: bool) -> Self { Self { instrumentation_test } }

    /// Evaluates the original short-circuit test, user and nullable process/package conditions.
    pub fn initialize_components(&self) -> bool {
        // Kotlin && short-circuits before BOTH nullable ActivityThread reads.
        // Kotlin String? == String? compares the original UTF-16 values; two
        // actual null results remain equal instead of choosing a local default.
        !self.instrumentation_test
            && unsafe { libc::getuid() as i32 / 100_000 } == 0
            && native_activity_thread_current_abi::current_process_name()
                == native_activity_thread_current_abi::current_package_name()
    }
}
