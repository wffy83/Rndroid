// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

//! The five IllegalStateException branches in SystemConfig.readPermissionsFromXml/readPermission.
//! Capture at the producer, before crossing any load/task boundary; never infer a class from text.
use native_future_task_abi::{Completion, Failure, UncaughtFailure};
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::{ffi::c_void, fmt};
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

pub struct ConfigException(pub Completion);
impl fmt::Debug for ConfigException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SystemConfig IllegalStateException")
    }
}
impl ConfigException {
    pub fn new(message: &str) -> Self {
        // XML strings are Unicode; retain the original message in the shared Throwable owner.
        unsafe {
            let trace = native_stack_trace_capture();
            let description = Description::utf8("java.lang.IllegalStateException", Some(message));
            let complete = description.code() == 0;
            let root = leaf::native_throwable_leaf_create(description, trace);
            let describe = if complete { Some(leaf::native_throwable_leaf_describe_utf8
                as native_throwable_text_abi::Describe) } else { None };
            let failure = UncaughtFailure {
                error: Failure { payload: root, destroy: Some(leaf::native_throwable_leaf_release), describe },
                thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
                readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
                    describe, print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                    unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception: true,
                } },
            };
            Self(Completion::exceptional(failure, leaf::native_throwable_leaf_retain))
        }
    }
}
