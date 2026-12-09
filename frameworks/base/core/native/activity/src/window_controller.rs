// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity's final anonymous WindowControllerCallback, not a second Task description.
use crate::native_activity::{ActivityBase, ActivityBaseReference};
use native_handler_runtime::CallbackFailure;
use crate::native_window::WindowControllerCallback;
use std::sync::{Arc, Weak};

pub(super) struct ActivityWindowController { activity: Weak<ActivityBase> }
impl ActivityWindowController {
    pub(super) fn new(activity: Weak<ActivityBase>) -> Arc<Self> { Arc::new(Self { activity }) }
    fn activity(&self) -> Result<ActivityBaseReference, CallbackFailure> {
        self.activity.upgrade().map(ActivityBaseReference)
            .ok_or_else(|| unavailable("released WindowControllerCallback Activity"))
    }
}
impl WindowControllerCallback for ActivityWindowController {
    fn toggle_freeform_windowing_mode(&self) -> Result<(), CallbackFailure> {
        let _token = self.activity()?.activity_token();
        Err(unavailable("ActivityClient.toggleFreeformWindowingMode"))
    }
    fn enter_picture_in_picture_mode_if_possible(&self) -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        let info = activity.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .activity_info.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // ActivityInfo.supportsPictureInPicture is this actual flag read. It is not a
        // default feature query or permission to replace the non-null PiP receiver.
        if info.flags & 0x400000 == 0 { return Ok(()); }
        Err(unavailable("Activity.enterPictureInPictureMode"))
    }
    fn is_task_root(&self) -> Result<bool, CallbackFailure> {
        let _token = self.activity()?.activity_token();
        Err(unavailable("ActivityClient.getTaskForActivity(onlyRoot=true)"))
    }
    fn update_status_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        activity.0.task_description.set_status_bar_color(color);
        activity.set_task_description(Some(&activity.0.task_description))
    }
    fn update_navigation_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        activity.0.task_description.set_navigation_bar_color(color);
        activity.set_task_description(Some(&activity.0.task_description))
    }
}
#[derive(Debug)]
struct ControllerUnpaired(&'static str);
impl std::fmt::Display for ControllerUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Activity WindowControllerCallback has not paired {}", self.0)
    }
}
impl std::error::Error for ControllerUnpaired {}
fn unavailable(receiver: &'static str) -> CallbackFailure {
    CallbackFailure::new(ControllerUnpaired(receiver))
}
