// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/modules/ExtServices/java/src/android/ext/services/notification/NotificationEntry.java
// Copyright (C) 2018 The Android Open Source Project

//! The reached Assistant NotificationEntry constructor, including its recovered Builder.
//! The incoming SBN's Notification object is adopted and changed in place; this is not
//! StatusBarNotification.cloneLight or an APP-side PackageManager re-query.

use native_audio_attributes_sdk::AudioAttributes;
use native_handler_runtime::CallbackFailure;
use native_notification_sdk::{BuilderApplicationInfo, NotificationValueError};
use native_notification_channel_sdk::NotificationChannel;
use native_service_context_client::{ApplicationResourceInfoView, ResourceStringView};
use native_service_context_client::{PackageManager, ServiceContext};
use native_status_bar_notification_sdk::StatusBarNotification;
use std::sync::Arc;

use crate::notification_assistant::SmsHelper;

const MATCH_ALL: i64 = 0x0002_0000;
const DEFAULT_CHANNEL_ID: &str = "miscellaneous";
const USER_LOCKED_SOUND: i32 = 0x20;
const USER_LOCKED_IMPORTANCE: i32 = 0x04;
const FLAG_HIGH_PRIORITY: i32 = 0x80;
const IMPORTANCE_UNSPECIFIED: i32 = -1000;

/// Only actual Android producer failures participate in Assistant's outer catch(Throwable).
/// A Native missing payload is an explicit P1 and cannot masquerade as a caught Java error.
pub(crate) enum EntryError {
    Original(CallbackFailure),
    Value(NotificationValueError),
    NativeGap(&'static str),
}
impl EntryError {
    pub(crate) fn is_original_throwable(&self) -> bool {
        let Self::Original(error) = self else { return false; };
        let Some(original) = error.uncaught() else { return false; };
        let known = !original.readout.context.is_null();
        // `uncaught()` retains an independent producer lease; this classification borrows only
        // its typed readout and must release that lease without inventing a Throwable class.
        unsafe {
            original
                .error
                .destroy
                .expect("original exception lease release")(original.error.payload);
        }
        known
    }
    pub(crate) fn into_failure(self) -> CallbackFailure {
        match self {
            Self::Original(error) => error,
            Self::Value(error) => {
                native_binder_failure_sdk::status_to_callback_failure(error.into_binder_status())
            }
            Self::NativeGap(message) => CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                message,
            )),
        }
    }
}

/// The original constructor retains its exact Service Context, cached PackageManager, Channel
/// parcel value, and SmsHelper; later suggestion/logging callbacks use this same entry object.
pub(crate) struct NotificationEntry {
    sbn: StatusBarNotification,
    _context: ServiceContext,
    _package_manager: PackageManager,
    _channel: NotificationChannel,
    _sms_helper: Arc<SmsHelper>,
    _target_sdk: i32,
    _pre_channels: bool,
    _attributes: AudioAttributes,
    _importance: i32,
}

impl NotificationEntry {
    /// `NotificationEntry` ctor in original order: recover/lighten SBN, PM target lookup,
    /// Channel/Notification audio selection, then in-place priority migration and importance.
    pub(crate) fn new(
        context: ServiceContext,
        package_manager: PackageManager,
        incoming: &StatusBarNotification,
        channel: NotificationChannel,
        sms_helper: Arc<SmsHelper>,
    ) -> Result<Self, EntryError> {
        let incoming_notification = incoming.notification();
        let incoming_fields = incoming_notification.snapshot();
        if incoming_fields.builder_application_info_present
            && incoming_fields.builder_application_info.is_none()
        {
            return Err(EntryError::NativeGap(
                "Notification Builder's nonnull ApplicationInfo has no paired resource payload",
            ));
        }
        let embedded = incoming_fields.builder_application_info;
        let builder_context = if let Some(info) = embedded.as_ref() {
            match with_resource_info_view(info, |view| {
                context.create_application_context_for_notification_builder(view, 4)
            })
            .map_err(EntryError::Original)?
            {
                Some(selected) => selected,
                None => {
                    native_log_output::error(
                        native_log_output::MAIN,
                        "Notification",
                        &format!("ApplicationInfo {} not found", info.package_name),
                    );
                    context
                        .notification_builder_base_context()
                        .map_err(EntryError::Original)?
                }
            }
        } else {
            context
                .notification_builder_base_context()
                .map_err(EntryError::Original)?
        };

        // Builder(Context, toAdopt) reads the two booleans before its conditional uiMode.
        let _tint = builder_context
            .tint_notification_action_buttons()
            .map_err(EntryError::Original)?;
        let night_enabled = builder_context
            .enable_night_mode()
            .map_err(EntryError::Original)?;
        let _night = if night_enabled {
            (builder_context
                .configuration_ui_mode()
                .map_err(EntryError::Original)?
                & 0x30)
                == 0x20
        } else {
            false
        };

        // recoverBuilder adopts the incoming Notification object. The returned lightweight
        // NotificationEntry SBN is a new wrapper around this same modified Notification.
        incoming_notification.clear_small_icon_for_entry(); // setSmallIcon(0)
                                                            // setLargeIcon(null) has no reached non-null large-icon field in this PRE_BOOT value.
        incoming_notification.stamp_recovered_creation_time();
        let selected_info = builder_context
            .with_application_info(copy_selected_application_info)
            .map_err(EntryError::Original)??;
        incoming_notification
            .set_builder_application_info(&selected_info);
        incoming_notification
            .finish_recovered_light()
            .map_err(EntryError::Value)?;
        let sbn = incoming.notification_entry_light()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
            .map_err(EntryError::Original)?;

        let mut target_sdk = 25; // Build.VERSION_CODES.N_MR1 constructor initial value.
        match package_manager
            .application_target_sdk_as_user(&sbn.package_name(), MATCH_ALL, sbn.user_id())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
            .map_err(EntryError::Original)?
        {
            Some(actual) => target_sdk = actual,
            None => {
                native_log_output::warning(
                    native_log_output::MAIN,
                    "NotificationEntry",
                    &format!("Couldn't look up {}", sbn.package_name()),
                );
            }
        }
        let default_channel: Vec<u16> = DEFAULT_CHANNEL_ID.encode_utf16().collect();
        let pre_channels =
            channel.id().as_deref() == Some(default_channel.as_slice()) && target_sdk < 26;
        let sbn_notification = sbn.notification();
        let notification = sbn_notification.snapshot();
        let mut attributes = channel
            .audio_attributes()
            .unwrap_or_else(AudioAttributes::notification_default);
        if pre_channels && channel.user_locked_fields() & USER_LOCKED_SOUND == 0 {
            if let Some(audio) = notification.audio_attributes.clone() {
                attributes = audio;
            } else if notification.audio_stream_type >= 0 {
                return Err(EntryError::NativeGap(
                    "legacy NotificationEntry audio stream Builder is not paired",
                ));
            } else {
                native_log_output::warning(
                    native_log_output::MAIN,
                    "NotificationEntry",
                    &format!("Invalid stream type: {}", notification.audio_stream_type),
                );
            }
        }

        let mut importance = channel.importance();
        let mut priority = notification.priority;
        if notification.flags & FLAG_HIGH_PRIORITY != 0 {
            priority = 2;
            sbn_notification.set_priority(priority);
        }
        priority = priority.clamp(-2, 2);
        sbn_notification.set_priority(priority);
        let requested_importance = match priority {
            -2 => 1,
            -1 => 2,
            0 => 3,
            1 | 2 => 4,
            _ => unreachable!(),
        };
        if pre_channels
            && (importance == IMPORTANCE_UNSPECIFIED
                || channel.user_locked_fields() & USER_LOCKED_IMPORTANCE != 0)
        {
            importance = if notification.full_screen_intent.is_some() {
                4
            } else {
                requested_importance
            };
        }

        Ok(Self {
            sbn,
            _context: context,
            _package_manager: package_manager,
            _channel: channel,
            _sms_helper: sms_helper,
            _target_sdk: target_sdk,
            _pre_channels: pre_channels,
            _attributes: attributes,
            _importance: importance,
        })
    }

    /// Original adjustment and live-notification consumers keep this rebuilt SBN.
    pub(crate) fn sbn(&self) -> &StatusBarNotification {
        &self.sbn
    }
}

fn malformed_resource_view() -> EntryError {
    EntryError::NativeGap(
        "Notification Builder Context supplied an invalid ApplicationInfo resource view",
    )
}

/// Clone the selected LoadedApk ApplicationInfo before its synchronous borrowed callback ends.
/// A cache hit can select a different snapshot from the incoming Notification's embedded value.
pub(crate) fn copy_selected_application_info(
    view: &ApplicationResourceInfoView,
) -> Result<BuilderApplicationInfo, EntryError> {
    fn field(view: ResourceStringView) -> Result<Option<String>, EntryError> {
        if !view.present {
            return Ok(None);
        }
        if view.bytes.is_null() {
            return Err(malformed_resource_view());
        }
        let bytes = unsafe { std::slice::from_raw_parts(view.bytes, view.len) };
        std::str::from_utf8(bytes)
            .map(|text| Some(text.to_owned()))
            .map_err(|_| malformed_resource_view())
    }
    fn required(view: ResourceStringView) -> Result<String, EntryError> {
        field(view)?.ok_or_else(malformed_resource_view)
    }
    fn array(
        data: *const ResourceStringView,
        length: usize,
    ) -> Result<Vec<Option<String>>, EntryError> {
        if length != 0 && data.is_null() {
            return Err(malformed_resource_view());
        }
        let elements = if length == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(data, length) }
        };
        elements.iter().copied().map(field).collect()
    }
    let splits = array(view.split_resource_paths, view.split_resource_paths_len)?
        .into_iter()
        .map(|path| path.ok_or_else(malformed_resource_view))
        .collect::<Result<Vec<_>, _>>()?;
    let libraries = array(view.shared_library_files, view.shared_library_files_len)?
        .into_iter()
        .map(|path| path.ok_or_else(malformed_resource_view))
        .collect::<Result<Vec<_>, _>>()?;
    let overlays = view
        .overlay_paths_present
        .then(|| array(view.overlay_paths, view.overlay_paths_len))
        .transpose()?;
    let splits_config = if view.base_configuration_splits_present {
        if view.base_configuration_splits_len != 0 && view.base_configuration_splits.is_null() {
            return Err(malformed_resource_view());
        }
        Some(if view.base_configuration_splits_len == 0 {
            Vec::new()
        } else {
            unsafe {
                std::slice::from_raw_parts(
                    view.base_configuration_splits,
                    view.base_configuration_splits_len,
                )
                .to_vec()
            }
        })
    } else {
        None
    };
    Ok(BuilderApplicationInfo {
        package_name: required(view.package_name)?,
        uid: view.uid,
        target_sdk: view.target_sdk,
        debuggable: view.debuggable,
        create_timestamp: view.create_timestamp,
        package_generation: view.package_generation,
        data_dir: field(view.data_dir)?,
        credential_protected_data_dir: field(view.credential_protected_data_dir)?,
        device_protected_data_dir: field(view.device_protected_data_dir)?,
        default_to_device_protected_storage: view.default_to_device_protected_storage,
        base_resource_path: required(view.base_resource_path)?,
        split_resource_paths: splits,
        shared_library_files: libraries,
        overlay_paths: overlays,
        base_configuration_splits: splits_config,
    })
}

/// Borrow the Notification owner value as the Context owner's C view for exactly one call.
/// The Context owner deep-copies what it retains; no APP cache or Rust ABI crosses the DSO.
pub(crate) fn with_resource_info_view<T>(
    info: &BuilderApplicationInfo,
    call: impl FnOnce(&ApplicationResourceInfoView) -> T,
) -> T {
    let split_paths: Vec<_> = info
        .split_resource_paths
        .iter()
        .map(|path| ResourceStringView::required(path))
        .collect();
    let libraries: Vec<_> = info
        .shared_library_files
        .iter()
        .map(|path| ResourceStringView::required(path))
        .collect();
    let overlays: Option<Vec<_>> = info.overlay_paths.as_ref().map(|paths| {
        paths
            .iter()
            .map(|path| ResourceStringView::optional(path.as_deref()))
            .collect()
    });
    let view = ApplicationResourceInfoView {
        package_name: ResourceStringView::required(&info.package_name),
        uid: info.uid,
        target_sdk: info.target_sdk,
        debuggable: info.debuggable,
        create_timestamp: info.create_timestamp,
        package_generation: info.package_generation,
        data_dir: ResourceStringView::optional(info.data_dir.as_deref()),
        credential_protected_data_dir: ResourceStringView::optional(
            info.credential_protected_data_dir.as_deref(),
        ),
        device_protected_data_dir: ResourceStringView::optional(
            info.device_protected_data_dir.as_deref(),
        ),
        default_to_device_protected_storage: info.default_to_device_protected_storage,
        base_resource_path: ResourceStringView::required(&info.base_resource_path),
        split_resource_paths: split_paths.as_ptr(),
        split_resource_paths_len: split_paths.len(),
        shared_library_files: libraries.as_ptr(),
        shared_library_files_len: libraries.len(),
        overlay_paths: overlays.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        overlay_paths_len: overlays.as_ref().map_or(0, Vec::len),
        overlay_paths_present: overlays.is_some(),
        base_configuration_splits: info
            .base_configuration_splits
            .as_ref()
            .map_or(std::ptr::null(), Vec::as_ptr),
        base_configuration_splits_len: info.base_configuration_splits.as_ref().map_or(0, Vec::len),
        base_configuration_splits_present: info.base_configuration_splits.is_some(),
    };
    call(&view)
}
