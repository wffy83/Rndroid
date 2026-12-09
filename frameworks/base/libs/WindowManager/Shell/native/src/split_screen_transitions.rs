// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/splitscreen/SplitScreenTransitions.java
// Copyright (C) 2021 The Android Open Source Project

//! Original SplitScreenTransitions constructor/defaults, not animation execution.
use crate::{handler_executor::Runnable, stage_coordinator::StageCoordinator,
    transaction_pool::TransactionPool, transitions::Transitions};
use native_application_abi::LocalFieldValue;
use native_surface_control_sdk::Transaction;
use std::sync::{Arc, Mutex, Weak};
struct Fields {
    _pending_dismiss: Option<LocalFieldValue>, _pending_enter: Option<LocalFieldValue>,
    _pending_resize: Option<LocalFieldValue>, _animating_transition: Option<binder::SpIBinder>,
    _active_remote_handler: Option<LocalFieldValue>,
    _animations: Vec<native_value_animator_client::ValueAnimator>,
    _finish_callback: Option<Arc<Runnable>>, _finish_transaction: Option<Transaction>,
}
struct RemoteFinishCallback { _enclosing: Weak<SplitScreenTransitions> }
/// The actual initial SplitScreenTransitions object held by the same Stage.
pub struct SplitScreenTransitions {
    _pool: Weak<TransactionPool>, _transitions: Weak<Transitions>, _on_finish: Arc<Runnable>,
    _stage: Weak<StageCoordinator>, _remote_finish: Arc<RemoteFinishCallback>, _fields: Mutex<Fields>,
}
impl SplitScreenTransitions {
    /// Original four constructor assignments after field initializer defaults.
    pub fn new(pool: &Arc<TransactionPool>, transitions: &Arc<Transitions>, on_finish: Arc<Runnable>,
        stage: Weak<StageCoordinator>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { _pool: Arc::downgrade(pool), _transitions: Arc::downgrade(transitions),
            _on_finish: on_finish, _stage: stage, _remote_finish: Arc::new(RemoteFinishCallback { _enclosing: same.clone() }),
            _fields: Mutex::new(Fields { _pending_dismiss: None, _pending_enter: None, _pending_resize: None,
                _animating_transition: None, _active_remote_handler: None, _animations: Vec::new(),
                _finish_callback: None, _finish_transaction: None }) })
    }
}
