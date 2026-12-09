// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual same-record ActivityThread configuration receiver and callback ordering.
use super::activity_client_record::{ActivityClientRecord, LaunchedActivityReference};
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::app_image_components::NativeImageActivity;
use super::size_configuration_buckets::SizeConfigurationBuckets;
use super::{lock_unpoisoned, ActivityThreadDispatcher, ActivityThreadStartupError};
use binder::SpIBinder;
use crate::native_configuration::{Configuration, ConfigurationReference};
use native_handler_runtime::CallbackFailure;
use std::rc::Rc;

const INVALID_DISPLAY: i32 = -1;
const PINNED: i32 = 2;
const CONFIG_LOCALE: u32 = 4;

extern "C" { fn native_hwui_free_text_layout_caches(); }

impl ActivityThreadDispatcher {
    // ActivityConfigurationChangeItem/MoveToDisplayItem.preExecute calls this on
    // the original transaction thread, before posting its callback to main H.
    pub(super) fn update_pending_activity_configuration(&self, token: &SpIBinder,
        configuration: &ConfigurationReference) {
        let mut pending = lock_unpoisoned(&self.pending_activity_configurations);
        if pending.get(token).map_or(false, |old|
            !is_other_seq_newer(&old.snapshot(), Some(&configuration.snapshot()))) {
            return;
        }
        pending.insert(token.clone(), configuration.clone());
    }

}

impl MainActivityThreadDispatcher {
    pub(super) fn handle_activity_configuration_changed(&self, record: &Rc<ActivityClientRecord>,
        override_config: &ConfigurationReference, mut display_id: i32,
        always_report_change: bool) -> Result<(), CallbackFailure> {
        let owner = self.owner();
        {
            let mut pending = lock_unpoisoned(&owner.pending_activity_configurations);
            let incoming = override_config.snapshot();
            let newer = pending.get(record.token()).map(|value| value.snapshot());
            if is_other_seq_newer(&incoming, newer.as_ref()) { return Ok(()); }
            pending.remove(record.token());
        }

        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        if display_id == INVALID_DISPLAY { display_id = base.display_id()?; }
        let moved = different_display(base.display_id()?, display_id);
        if let Some(previous) = record.override_configuration() {
            if !is_other_seq_newer(&previous.snapshot(), Some(&override_config.snapshot())) && !moved {
                return Ok(());
            }
        }

        // Commit the incoming same object before Decor lookup and every callback.
        // No RefCell/monitor guard remains live across APP, RM or ViewRoot dispatch.
        record.set_override_configuration(override_config.clone());
        let view_root = unsafe { base.decor_view_root() }?;
        let compat_configuration = lock_unpoisoned(&owner.configuration_controller)
            .compat_configuration();
        let configuration = compat_configuration
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reported = self.perform_configuration_changed_for_activity(record, &activity,
            &configuration, if moved { display_id } else { base.display_id()? }, always_report_change)?;
        if let Some(view_root) = view_root {
            if moved { unsafe { view_root.on_moved_to_display(display_id, reported.as_ref()) }?; }
            unsafe { view_root.update_configuration(display_id) }?;
        }
        // AOSP's mSomeActivitiesChanged is only consumed by the Java/Dalvik GC
        // watcher. No Native GC watcher, substitute heap limit or thread is added.
        Ok(())
    }

    fn perform_configuration_changed_for_activity(&self, record: &ActivityClientRecord,
        activity: &LaunchedActivityReference, base_config: &Configuration, display_id: i32,
        always_report_change: bool) -> Result<Option<ConfigurationReference>, CallbackFailure> {
        let temporary = record.temporary_configuration();
        temporary.set_to(base_config);
        let override_config = record.override_configuration();
        if let Some(override_config) = &override_config {
            temporary.update_from(&override_config.snapshot(), self.is_system())
                .map_err(boundary)?;
        }
        let reported = self.perform_activity_configuration_changed(record, activity,
            temporary, override_config.as_ref(), display_id, always_report_change)?;
        let current = activity.base_reference().current_configuration()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if current.diff(&temporary.snapshot()) & CONFIG_LOCALE != 0 {
            unsafe { native_hwui_free_text_layout_caches(); }
        }
        Ok(reported)
    }

    fn perform_activity_configuration_changed(&self, record: &ActivityClientRecord,
        activity: &LaunchedActivityReference, new_config: &ConfigurationReference,
        am_override: Option<&ConfigurationReference>, display_id: i32,
        always_report_change: bool) -> Result<Option<ConfigurationReference>, CallbackFailure> {
        let base = activity.base_reference();
        let token = base.activity_token();
        self.handle_windowing_mode_change(record, activity, new_config)?;

        let value = new_config.snapshot();
        let moved = different_display(base.display_id()?, display_id);
        // Activity.getResources is virtual. This main-H receiver keeps the whole
        // record/component lease alive while synchronously invoking the actual
        // APP adapter; the base Arc alone does not grant foreign-thread access.
        let resource_config = unsafe { base.resources_configuration() }?;
        let has_public_difference = resource_config.diff_public_only(&value) != 0;
        let should_update = has_public_difference || should_update_resources(token.as_ref(),
            &resource_config, &value, am_override, moved, has_public_difference)?;
        let current = base.current_configuration()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let buckets = record.size_configurations();
        let should_report = should_report_change(&current, &value, buckets.as_ref(),
            base.real_configuration_changes()?, always_report_change);
        if !should_update && !should_report { return Ok(None); }

        let wrapper_override = base.override_configuration();
        let final_override = new_configuration_with_override(
            am_override, wrapper_override.as_ref(), self.is_system())?;
        let final_override_value = final_override.as_ref().map(ConfigurationReference::snapshot);
        let token = token.as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "nullable Activity token ResourcesManager update is not paired")))?;
        crate::native_resources_manager::update_resources_for_activity(token,
            final_override_value.as_ref(), display_id)?;
        let report = configuration_with_override(new_config,
            wrapper_override.as_ref(), self.is_system())?;

        if moved {
            base.dispatch_moved_to_display(display_id, &report, ||
                activity.on_moved_to_display(display_id, &report)
                    .map_err(|error| error.into_callback_failure()))?;
        }
        base.clear_configuration_change_flags();
        if should_report {
            // These are real fields on the factory-created base, not AT mirrors.
            // The APP super call alone sets called=true; success is never invented.
            base.begin_configuration_callback(&new_config.snapshot());
            if activity.is_settings_fallback_home() {
                unsafe { base.super_on_configuration_changed(activity.callbacks(), &report)?; }
            } else {
                activity.on_configuration_changed(&report)
                    .map_err(|error| error.into_callback_failure())?;
            }
            if !base.configuration_callback_called() {
                return Err(super_not_called(&format!("Activity {} did not call through to super.onConfigurationChanged()",
                    activity.local_class_name()?)));
            }
        }
        // Any legitimate APP mutation is in this same object; the ViewRoot suffix
        // receives this exact reference rather than a pre-callback copied value.
        Ok(Some(report))
    }

    fn handle_windowing_mode_change(&self, record: &ActivityClientRecord,
        activity: &NativeImageActivity, configuration: &ConfigurationReference)
        -> Result<(), CallbackFailure> {
        let new_mode = configuration.snapshot().window.windowing_mode;
        let old_mode = record.last_reported_windowing_mode();
        if new_mode == old_mode { return Ok(()); }
        let base = activity.base_reference();
        if new_mode == PINNED {
            unsafe { base.dispatch_picture_in_picture_mode_changed(true, configuration, ||
                activity.on_picture_in_picture_mode_changed(true, configuration)
                    .map_err(|error| error.into_callback_failure())) }?;
        } else if old_mode == PINNED {
            unsafe { base.dispatch_picture_in_picture_mode_changed(false, configuration, ||
                activity.on_picture_in_picture_mode_changed(false, configuration)
                    .map_err(|error| error.into_callback_failure())) }?;
        }
        let old_multi = old_mode != 0 && old_mode != 1;
        let new_multi = new_mode != 0 && new_mode != 1;
        if old_multi != new_multi {
            unsafe { base.dispatch_multi_window_mode_changed(new_multi, configuration, ||
                activity.on_multi_window_mode_changed(new_multi, configuration)
                    .map_err(|error| error.into_callback_failure())) }?;
        }
        // A failure in either actual callback keeps the preceding mode value.
        record.set_last_reported_windowing_mode(new_mode);
        Ok(())
    }
}

fn different_display(old: i32, new: i32) -> bool { new != INVALID_DISPLAY && old != new }

fn bounds_changed(old: &Configuration, new: &Configuration) -> bool {
    old.window.bounds != new.window.bounds || old.window.max_bounds != new.window.max_bounds
}

fn should_update_resources(token: Option<&SpIBinder>, old: &Configuration, new: &Configuration,
    override_config: Option<&ConfigurationReference>, moved: bool, public_change: bool)
    -> Result<bool, CallbackFailure> {
    if moved { return Ok(true); }
    let override_value = override_config.map(ConfigurationReference::snapshot);
    if !crate::native_resources_manager::is_same_resources_override_config(token,
        override_value.as_ref()) { return Ok(true); }
    if bounds_changed(old, new) { return Ok(true); }
    let old_rotation = old.window.display_rotation;
    let new_rotation = new.window.display_rotation;
    if old_rotation != -1 && new_rotation != -1 && old_rotation != new_rotation { return Ok(true); }
    Ok(public_change)
}

fn should_report_change(old: &Configuration, new: &Configuration,
    buckets: Option<&SizeConfigurationBuckets>, handled: u32, always_report: bool) -> bool {
    if bounds_changed(old, new) { return true; }
    let public_diff = old.diff_public_only(new);
    if public_diff == 0 { return false; }
    if always_report { return true; }
    let filtered = SizeConfigurationBuckets::filter_diff(public_diff, old, new, buckets);
    let diff = if filtered != 0 { filtered } else { public_diff };
    !handled & diff == 0
}

fn new_configuration_with_override(base: Option<&ConfigurationReference>,
    override_config: Option<&Configuration>, is_system: bool)
    -> Result<Option<ConfigurationReference>, CallbackFailure> {
    // createNewConfigAndUpdateIfNotNull returns its original (possibly null) base
    // if the ContextThemeWrapper override is null. It does not construct EMPTY.
    let Some(override_config) = override_config else { return Ok(base.cloned()); };
    let base = base.ok_or_else(null_configuration_copy)?;
    Ok(Some(configuration_with_override(base, Some(override_config), is_system)?))
}

fn configuration_with_override(base: &ConfigurationReference,
    override_config: Option<&Configuration>, is_system: bool)
    -> Result<ConfigurationReference, CallbackFailure> {
    let Some(override_config) = override_config else { return Ok(base.clone()); };
    let configuration = ConfigurationReference::copy_of(&base.snapshot());
    configuration.update_from(override_config, is_system).map_err(boundary)?;
    Ok(configuration)
}

fn null_configuration_copy() -> CallbackFailure {
    // Configuration(Configuration null) reaches setTo's first fontScale field read.
    // This is its actual NPE producer/message, not a category inferred from a status.
    const TEXT: &[u8] = b"Attempt to read from field 'float android.content.res.Configuration.fontScale' on a null object reference in method 'void android.content.res.Configuration.setTo(android.content.res.Configuration)'";
    let mut message = [0_u16; TEXT.len()];
    for (unit, byte) in message.iter_mut().zip(TEXT) { *unit = u16::from(*byte); }
    native_throwable_sdk::null_pointer_message(Some(&message))
}

// Same overflow/wrap rule as Configuration.isOtherSeqNewer, including Java's
// Math.abs(Integer.MIN_VALUE), which remains negative rather than becoming i64.
fn is_other_seq_newer(current: &Configuration, other: Option<&Configuration>) -> bool {
    let Some(other) = other else { return false; };
    if current.seq == 0 || other.seq == 0 { return true; }
    let difference = other.seq.wrapping_sub(current.seq);
    if difference.wrapping_abs() > 0x1000_0000 { difference < 0 } else { difference > 0 }
}

fn boundary(detail: String) -> CallbackFailure {
    ActivityThreadStartupError::from(detail).into_callback_failure()
}

pub(super) fn super_not_called(message: &str) -> CallbackFailure {
    let message: Vec<u16> = message.encode_utf16().collect();
    crate::native_os_exceptions::super_not_called_exception::SuperNotCalledException::with_message(
        Some(&message))
        .map(|exception| exception.into_failure())
        .unwrap_or_else(|failure| failure)
}
