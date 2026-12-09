// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ActivityRecordInputSink's constructor, retained by its one ActivityRecord.
//!
//! InputWindowHandle and child SurfaceControl are lazy in API 34; their later transaction and
//! touch-passthrough consumers remain in this WMS owner when ActivityRecord reaches layout.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::input_window_handle_wrapper::InputWindowHandleWrapper;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use native_framework::native_input_window_handle::InputWindowHandle;
use std::sync::{Arc, Mutex, Weak};

const ENABLE_TOUCH_OPAQUE_ACTIVITIES: i64 = 194_480_991;

#[allow(dead_code)] // Held by the completed ActivityRecord constructor and later surface pass.
pub(in crate::window_manager) struct ActivityRecordInputSink {
    activity: Weak<ActivityRecord>,
    is_compat_enabled: bool,
    name: String,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    input_window_handle_wrapper: Mutex<Option<Arc<Mutex<InputWindowHandleWrapper>>>>,
}

impl ActivityRecordInputSink {
    pub(in crate::window_manager) fn apply_changes_to_surface_if_changed(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        let wrapper = self.input_window_handle_wrapper()?;
        if self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            let activity = self.activity.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "ActivityRecordInputSink activity released"))?;
            let surface = activity.create_input_sink_surface(&self.name)?;
            transaction.set_layer(&surface, i32::MIN)?;
            *self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(surface);
        }
        let surface = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut wrapper = wrapper.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if wrapper.is_changed() {
            // This original synchronous native operation copies WindowInfo. It does not
            // invoke an Android callback or publish a borrow of the same handle.
            wrapper.apply_changes_to_surface(transaction, &surface)?;
        }
        Ok(())
    }

    fn input_window_handle_wrapper(&self)
        -> Result<Arc<Mutex<InputWindowHandleWrapper>>, CallbackFailure> {
        let activity = self.activity.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "ActivityRecordInputSink activity released"))?;
        let existing = self.input_window_handle_wrapper.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let wrapper = match existing {
            Some(wrapper) => wrapper,
            None => {
                let mut handle = InputWindowHandle::new_without_application(activity.display_id_for_launch_power()?);
                handle.replace_touchable_region_with_crop = true;
                handle.name = Some(self.name.to_utf16_vec());
                handle.layout_params_type = 2022;
                extern "C" { fn getpid() -> i32; fn getuid() -> u32; }
                handle.owner_pid = unsafe { getpid() };
                handle.owner_uid = unsafe { getuid() as i32 };
                handle.input_config = (1 << 2) | 1;
                let wrapper = Arc::new(Mutex::new(InputWindowHandleWrapper::new(handle)));
                *self.input_window_handle_wrapper.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(wrapper.clone());
                wrapper
            }
        };
        let below = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
            .map(|task| task.activity_below(activity.as_ref())).transpose()?.flatten();
        let uid = activity.info_value().uid;
        let passthrough = below.as_ref().map_or(false, |below|
            below.allowed_touch_uid_for_input_sink() == uid || below.info_value().uid == uid);
        let not_touchable = passthrough || !self.is_compat_enabled || activity.is_in_transition_for_input_sink()?;
        wrapper.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_input_config_masked(if not_touchable { 1 << 3 } else { 0 }, 1 << 3);
        let display_id = activity.display_id_for_launch_power()?;
        wrapper.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_display_id(display_id);
        Ok(wrapper)
    }
    pub(in crate::window_manager) fn release_surface_control(&self) -> Result<(), CallbackFailure> {
        let surface = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(surface) = surface {
            surface.release()?;
            let previous = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
        Ok(())
    }
    /// Original constructor: CompatChanges query, diagnostic name, then optional source-record
    /// touch-pass-through mutation. No InputWindowHandle or SurfaceControl is created here.
    pub(in crate::window_manager) fn new(activity: &Arc<ActivityRecord>, source: Option<&Arc<ActivityRecord>>)
        -> Result<Self, CallbackFailure> {
        let is_compat_enabled = native_framework::native_compat_changes_client::is_change_enabled_by_uid(
            ENABLE_TOUCH_OPAQUE_ACTIVITIES, activity.info_value().uid).map_err(CallbackFailure::new)?;
        extern "C" { fn arc4random() -> u32; }
        let hash = unsafe { arc4random() } & 0x7fff_ffff;
        let component = activity.activity_component_for_input_sink()?;
        let name = format!("{hash:x} ActivityRecordInputSink {}",
            component.flatten_to_short_string());
        if let Some(source) = source {
            source.set_allowed_touch_uid(activity.info_value().uid);
        }
        Ok(Self { activity: Arc::downgrade(activity), is_compat_enabled, name,
            surface_control: Mutex::new(None), input_window_handle_wrapper: Mutex::new(None) })
    }
}
