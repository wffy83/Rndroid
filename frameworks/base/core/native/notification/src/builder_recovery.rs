// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Notification.java
// Copyright (C) 2007 The Android Open Source Project

//! Platform-only reached Notification.Builder recovery and comparison.
//!
//! The original Notification value remains the adopted object. Context creation is supplied
//! by its actual Context owner; this module retains that returned lease and performs Builder's
//! resource reads in their original order. APP Notification values do not gain platform
//! Context or Handler dependencies from this separate same-owner compilation boundary.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{ApplicationResourceInfoView, NotificationBuilderContext, ResourceStringView};
use native_handler_runtime::CallbackFailure;
use crate::native_notification::{BuilderApplicationInfo, NotificationLease};
use std::{ffi::c_void, io};

fn missing(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, message))
}

fn callback_result(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

/// Borrow the Notification owner's embedded ApplicationInfo during the actual Context call.
/// Its receiver copies retained facts; the view and its arrays never escape this call.
pub fn with_resource_info_view<T>(info: &BuilderApplicationInfo,
    call: impl FnOnce(&ApplicationResourceInfoView) -> T) -> T {
    let splits: Vec<_> = info.split_resource_paths.iter().map(|path| ResourceStringView::required(path)).collect();
    let libraries: Vec<_> = info.shared_library_files.iter().map(|path| ResourceStringView::required(path)).collect();
    let overlays: Option<Vec<_>> = info.overlay_paths.as_ref().map(|paths| paths.iter()
        .map(|path| ResourceStringView::optional(path.as_deref())).collect());
    let view = ApplicationResourceInfoView {
        package_name: ResourceStringView::required(&info.package_name), uid: info.uid,
        target_sdk: info.target_sdk, debuggable: info.debuggable,
        create_timestamp: info.create_timestamp, package_generation: info.package_generation,
        data_dir: ResourceStringView::optional(info.data_dir.as_deref()),
        credential_protected_data_dir: ResourceStringView::optional(info.credential_protected_data_dir.as_deref()),
        device_protected_data_dir: ResourceStringView::optional(info.device_protected_data_dir.as_deref()),
        default_to_device_protected_storage: info.default_to_device_protected_storage,
        base_resource_path: ResourceStringView::required(&info.base_resource_path),
        split_resource_paths: splits.as_ptr(), split_resource_paths_len: splits.len(),
        shared_library_files: libraries.as_ptr(), shared_library_files_len: libraries.len(),
        overlay_paths: overlays.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        overlay_paths_len: overlays.as_ref().map_or(0, Vec::len), overlay_paths_present: overlays.is_some(),
        base_configuration_splits: info.base_configuration_splits.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        base_configuration_splits_len: info.base_configuration_splits.as_ref().map_or(0, Vec::len),
        base_configuration_splits_present: info.base_configuration_splits.is_some(),
    };
    call(&view)
}

/// Actual adopted Builder, retaining Context resources and constructor flags even when the
/// current unstyled notification has no custom views, actions, or people.
pub struct RecoveredBuilder {
    context: NotificationBuilderContext,
    notification: NotificationLease,
    _retained_tint_action_buttons: bool,
    _retained_in_night_mode: bool,
    style: Option<RestoredBigTextStyle>,
}

// One canonical Style object, not a second Notification or a template-name-only acceptance.
// Retain the base restore fields even though the current visible comparison reads bigText.
struct RestoredBigTextStyle {
    _summary_text_set: bool,
    _summary_text: Option<Vec<u16>>,
    _big_content_title: Option<Vec<u16>>,
    big_text: Option<Vec<u16>>,
}

impl RecoveredBuilder {
    /// Original Builder(Context,Notification) prefix, after recoverBuilder selects Context.
    pub fn adopt(context: NotificationBuilderContext, notification: NotificationLease)
        -> Result<Self, CallbackFailure> {
        let mut tint = false;
        callback_result(unsafe { (context.tint_notification_action_buttons)(context.object.as_ptr(), &mut tint) })?;
        let mut night_enabled = false;
        callback_result(unsafe { (context.enable_night_mode)(context.object.as_ptr(), &mut night_enabled) })?;
        let mut night = false;
        if night_enabled {
            let mut mode = 0;
            callback_result(unsafe { (context.configuration_ui_mode)(context.object.as_ptr(), &mut mode) })?;
            night = mode & 0x30 == 0x20;
        }
        let fields = notification.snapshot();
        if fields.action_count.map_or(false, |count| count != 0) {
            return Err(missing("Notification.Builder adopted nonempty Action payload is unpaired"));
        }
        if fields.extra_people_list_present {
            return Err(missing("Notification.Builder adopted EXTRA_PEOPLE_LIST payload is unpaired"));
        }
        if fields.small_icon.is_none() && fields.legacy_icon != 0 {
            return Err(missing("Notification.Builder legacy icon setSmallIcon value writer is unpaired"));
        }
        if fields.large_icon.is_none() && fields.legacy_large_icon_present {
            return Err(missing("Notification.Builder legacy Bitmap Icon conversion is unpaired"));
        }
        if !fields.style_complete {
            return Err(missing("Notification.Builder template String producer is unpaired"));
        }
        let style = match fields.extra_template.as_ref().filter(|template| !template.is_empty()) {
            None => None,
            Some(template) if template.as_slice() ==
                "android.app.Notification$BigTextStyle".to_utf16_vec().as_slice() => {
                Some(RestoredBigTextStyle {
                    _summary_text_set: fields.extra_summary_text_present,
                    _summary_text: if fields.extra_summary_text_present { fields.extra_summary_text.clone() } else { None },
                    _big_content_title: if fields.content_title_big_present { fields.content_title_big.clone() } else { None },
                    big_text: if fields.extras_usage_keys & crate::native_notification::EXTRAS_USAGE_BIG_TEXT != 0 {
                        fields.extra_big_text.clone()
                    } else { None },
                })
            }
            Some(_) => return Err(missing("Notification.Builder other style construction/restoreFromExtras is unpaired")),
        };
        Ok(Self { context, notification, _retained_tint_action_buttons: tint,
            _retained_in_night_mode: night, style })
    }

    fn target_sdk(&self) -> Result<i32, CallbackFailure> {
        native_service_context_client::BuilderContext::from_lease(self.context.clone())
            .with_application_info(|info| info.target_sdk)
    }

    fn uses_standard_header(&self) -> Result<bool, CallbackFailure> {
        if self.notification.snapshot().uses_standard_header { return Ok(true); }
        let sdk = self.target_sdk()?;
        let fields = self.notification.snapshot();
        if !fields.remote_views_complete { return Err(missing("Notification.Builder RemoteViews references are unpaired")); }
        if sdk >= 24 && !fields.content_view_present && !fields.big_content_view_present { return Ok(true); }
        if fields.content_view_present || fields.big_content_view_present {
            return Err(missing("Notification.Builder STANDARD_LAYOUTS actual layout getter is unpaired"));
        }
        Ok(true)
    }

    /// Original BigTextStyle text first; null/empty reads EXTRA_TEXT again from the same value.
    pub fn history_text(&self) -> Option<Vec<u16>> {
        let mut text = self.notification.snapshot().content_text;
        if let Some(style) = &self.style { text = style.big_text.clone(); }
        if text.as_ref().map_or(true, Vec::is_empty) { self.notification.snapshot().content_text } else { text }
    }

    /// Original style comparison for these adopted Builders. A present style does not reach
    /// here until its constructor and restored payload above are actually implemented.
    pub fn styles_differ(&self, other: &Self) -> Result<bool, CallbackFailure> {
        match (&self.style, &other.style) {
            (None, None) => Ok(false),
            (Some(first), Some(second)) => {
                let value_of = |text: &Option<Vec<u16>>| text.clone()
                    .unwrap_or_else(|| "null".to_utf16_vec());
                Ok(value_of(&first.big_text) != value_of(&second.big_text))
            }
            _ => Ok(true),
        }
    }

    /// Original usesStandardHeader-first comparison, then content/big/heads-up references.
    pub fn remote_views_differ(&self, other: &Self) -> Result<bool, CallbackFailure> {
        if self.uses_standard_header()? != other.uses_standard_header()? { return Ok(true); }
        let first = self.notification.snapshot();
        let second = other.notification.snapshot();
        if !first.remote_views_complete || !second.remote_views_complete {
            return Err(missing("Notification.areRemoteViewsChanged references are unpaired"));
        }
        for (a, b) in [(first.content_view_present, second.content_view_present),
            (first.big_content_view_present, second.big_content_view_present),
            (first.heads_up_content_view_present, second.heads_up_content_view_present)] {
            if a != b { return Ok(true); }
            if a { return Err(missing("Notification.areRemoteViewsChanged layout/sequence payload is unpaired")); }
        }
        Ok(false)
    }
}
