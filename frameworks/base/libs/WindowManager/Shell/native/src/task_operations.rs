// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/windowdecor/TaskOperations.java
// Copyright (C) 2023 The Android Open Source Project

//! Original TaskOperations constructor state, not a new task authority.
//! Caption's disabled-transitions constructor evaluates only these assignments.
use crate::sync_transaction_queue::SyncTransactionQueue;
use native_application_client::InwardApplicationContext;
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original FreeformTaskTransitionStarter implemented by its actual Shell handler.
/// This interface neither constructs that handler nor supplies a replacement.
pub trait FreeformTaskTransitionStarter: Send + Sync {
    /// Original startWindowingModeTransition.
    fn start_windowing_mode_transition(&self, target: i32, transaction: &WindowContainerTransaction)
        -> Result<(), CallbackFailure>;
    /// Original startMinimizedModeTransition.
    fn start_minimized_mode_transition(&self, transaction: &WindowContainerTransaction)
        -> Result<(), CallbackFailure>;
    /// Original startRemoveTransition.
    fn start_remove_transition(&self, transaction: &WindowContainerTransaction)
        -> Result<(), CallbackFailure>;
}
/// Same original assignments. No operation/query/transaction is evaluated here.
pub(crate) struct TaskOperations {
    #[allow(dead_code)]
    transition_starter: Option<Arc<dyn FreeformTaskTransitionStarter>>,
    #[allow(dead_code)]
    context: InwardApplicationContext,
    #[allow(dead_code)]
    sync: Arc<SyncTransactionQueue>,
}
impl TaskOperations {
    pub(crate) fn new(transition_starter: Option<Arc<dyn FreeformTaskTransitionStarter>>,
        context: InwardApplicationContext, sync: Arc<SyncTransactionQueue>) -> Self {
        Self { transition_starter, context, sync }
    }
}
