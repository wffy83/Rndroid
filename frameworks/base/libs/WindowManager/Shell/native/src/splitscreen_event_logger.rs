// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/splitscreen/SplitscreenEventLogger.java
// Copyright (C) 2021 The Android Open Source Project

//! Original SplitscreenEventLogger constructor, not a second Framework event/random owner.
use native_instance_id_sequence_sdk::InstanceIdSequence;
/// Original initial logger fields; positive session/UI log paths are not supplied here.
pub struct SplitscreenEventLogger {
    _id_sequence: InstanceIdSequence,
    _logger_session_id: Option<native_application_abi::SharedReference>, _drag_enter_position: i32,
    _enter_session_id: Option<native_application_abi::SharedReference>, _last_main_stage_position: i32,
    _last_main_stage_uid: i32, _last_side_stage_position: i32, _last_side_stage_uid: i32,
    _last_split_ratio: f32, _enter_reason: i32,
}
impl SplitscreenEventLogger {
    /// Exact original ctor: all sentinel defaults, then InstanceIdSequence(Integer.MAX_VALUE).
    pub fn new() -> Self {
        Self { _id_sequence: InstanceIdSequence::new(i32::MAX), _logger_session_id: None,
            _drag_enter_position: 0, _enter_session_id: None, _last_main_stage_position: -1,
            _last_main_stage_uid: -1, _last_side_stage_position: -1, _last_side_stage_uid: -1,
            _last_split_ratio: -1.0, _enter_reason: 0 }
    }
}
impl Default for SplitscreenEventLogger {
    fn default() -> Self { Self::new() }
}
