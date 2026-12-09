// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/startingsurface/StartingWindowTypeAlgorithm.java
// Copyright (C) 2021 The Android Open Source Project

//! Original StartingWindowTypeAlgorithm interface and its phone implementation.
use crate::shell_protolog::ShellProtoLog;
use native_handler_runtime::CallbackFailure;
use native_task_organizer_sdk::StartingWindowInfo;
use std::sync::Arc;

/// Original STARTING_WINDOW_TYPE_* values.
pub mod types {
    /// NONE.
    pub const NONE: i32 = 0;
    /// SPLASH_SCREEN.
    pub const SPLASH_SCREEN: i32 = 1;
    /// SNAPSHOT.
    pub const SNAPSHOT: i32 = 2;
    /// SOLID_COLOR_SPLASH_SCREEN.
    pub const SOLID_COLOR_SPLASH_SCREEN: i32 = 3;
    /// LEGACY_SPLASH_SCREEN.
    pub const LEGACY_SPLASH_SCREEN: i32 = 4;
    /// WINDOWLESS.
    pub const WINDOWLESS: i32 = 5;
}

/// The same original algorithm object passed to StartingWindowController.
pub trait StartingWindowTypeAlgorithm: Send + Sync {
    /// Original getSuggestedWindowType.
    fn suggested_window_type(&self, info: &StartingWindowInfo) -> Result<i32, CallbackFailure>;
}

/// Original phone default, whose implicit constructor has no fields or work.
pub struct PhoneStartingWindowTypeAlgorithm { logging: Arc<ShellProtoLog> }
impl PhoneStartingWindowTypeAlgorithm {
    /// Original implicit no-argument constructor.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { logging: ShellProtoLog::new() })
    }
}
fn splashscreen_type(solid: bool, legacy: bool) -> i32 {
    if solid { types::SOLID_COLOR_SPLASH_SCREEN }
    else if legacy { types::LEGACY_SPLASH_SCREEN }
    else { types::SPLASH_SCREEN }
}
impl StartingWindowTypeAlgorithm for PhoneStartingWindowTypeAlgorithm {
    fn suggested_window_type(&self, info: &StartingWindowInfo) -> Result<i32, CallbackFailure> {
        let fields = info.fields()?;
        let parameter = fields.starting_window_type_parameter;
        let new_task = parameter & 0x01 != 0;
        let task_switch = parameter & 0x02 != 0;
        let process_running = parameter & 0x04 != 0;
        let allow_task_snapshot = parameter & 0x08 != 0;
        let activity_created = parameter & 0x10 != 0;
        let solid = parameter & 0x20 != 0;
        let legacy = parameter & (0x8000_0000_u32 as i32) != 0;
        let activity_drawn = parameter & 0x40 != 0;
        let windowless = parameter & 0x100 != 0;
        let task = info.task_info()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let top_is_home = task.top_activity_type() == 2;
        if self.logging.starting_window_enabled()? {
            let values: Vec<Vec<u16>> = [new_task, task_switch, process_running, allow_task_snapshot,
                activity_created, solid, legacy, activity_drawn, windowless, top_is_home].iter()
                .map(|value| value.to_string().encode_utf16().collect()).collect();
            let args: Vec<Option<&[u16]>> = values.iter().map(|value| Some(value.as_slice())).collect();
            self.logging.starting_window_log(1535727272, "preferredStartingWindowType newTask=%b, \
                taskSwitch=%b, processRunning=%b, allowTaskSnapshot=%b, activityCreated=%b, \
                isSolidColorSplashScreen=%b, legacySplashScreen=%b, activityDrawn=%b, windowless=%b, \
                topIsHome=%b", &args)?;
        }
        if windowless { return Ok(types::WINDOWLESS); }
        if !top_is_home && (!process_running || new_task || (task_switch && !activity_created)) {
            return Ok(splashscreen_type(solid, legacy));
        }
        if task_switch {
            if allow_task_snapshot {
                if fields.task_snapshot_present { return Ok(types::SNAPSHOT); }
                if !top_is_home { return Ok(types::SOLID_COLOR_SPLASH_SCREEN); }
            }
            if !activity_drawn && !top_is_home { return Ok(splashscreen_type(solid, legacy)); }
        }
        Ok(types::NONE)
    }
}

/// Original WMShellBaseModule optional override, otherwise the phone constructor.
/// A supplied override is retained unchanged, rather than converted to a default.
pub fn provide_starting_window_type_algorithm(
    override_value: Option<Arc<dyn StartingWindowTypeAlgorithm>>,
) -> Arc<dyn StartingWindowTypeAlgorithm> {
    match override_value {
        Some(value) => value,
        None => PhoneStartingWindowTypeAlgorithm::new(),
    }
}
