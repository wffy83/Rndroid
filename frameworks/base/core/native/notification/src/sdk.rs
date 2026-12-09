// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Notification.java
// Copyright (C) 2007 The Android Open Source Project

//! Pure Notification SDK ownership/value protocol; Notification state and algorithms stay Framework-owned.

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(not(native_framework_libcore))]
extern crate self as native_notification_sdk;

use binder::{SpIBinder, unstable_api::{new_spibinder, AIBinder}};
use native_audio_attributes_sdk::{AudioAttributes, AudioAttributesReference};
use std::ffi::c_void;
extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AIBinder_decStrong(binder: *mut AIBinder);
}

/// The ApplicationInfo installed by `Notification.addFieldsFromContext(ai, notification)`.
/// This is the same PackageManager result that NMS obtained in `fixNotification`, not a second
/// lookup by the receiving Assistant. Only the fields consumed by `createApplicationContext`
/// and its resource-package cache are carried across the same-version Native callback.
#[derive(Clone, Debug)]
pub struct BuilderApplicationInfo {
    /// Package name from the original ApplicationInfo.
    pub package_name: String,
    /// Application UID, including its user component.
    pub uid: i32,
    /// Original target SDK version.
    pub target_sdk: i32,
    /// Original debuggable ApplicationInfo flag.
    pub debuggable: bool,
    /// ApplicationInfo.createTimestamp sampled by its Package producer.
    pub create_timestamp: i64,
    /// Current Package resource generation; not a replacement for createTimestamp.
    pub package_generation: i64,
    /// Nullable default data directory.
    pub data_dir: Option<String>,
    /// Nullable credential-protected data directory.
    pub credential_protected_data_dir: Option<String>,
    /// Nullable device-protected data directory.
    pub device_protected_data_dir: Option<String>,
    /// Original default-to-device-protected-storage flag.
    pub default_to_device_protected_storage: bool,
    /// Base resource path used by LoadedApk.
    pub base_resource_path: String,
    /// Ordered split resource paths.
    pub split_resource_paths: Vec<String>,
    /// Ordered shared-library resource paths.
    pub shared_library_files: Vec<String>,
    /// Nullable overlay path array, retaining nullable elements.
    pub overlay_paths: Option<Vec<Option<String>>>,
    /// Nullable base-configuration split indices.
    pub base_configuration_splits: Option<Vec<i32>>,
}

/// Nullable UTF-8 bytes borrowed from the original producer; no Rust container crosses C.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BorrowedBytes {
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub data: *const u8,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub length: usize,
}
impl BorrowedBytes {
    /// Borrows the original nullable value until its enclosing synchronous call returns.
    pub fn from(value: Option<&str>) -> Self {
        value.map_or(
            Self {
                present: false,
                data: std::ptr::null(),
                length: 0,
            },
            |value| Self {
                present: true,
                data: value.as_ptr(),
                length: value.len(),
            },
        )
    }
    /// Copies only the borrowed value, preserving null and its original units.
    ///
    /// # Safety
    /// Every present pointer and array must remain valid for this synchronous copy.
    pub unsafe fn owned(self) -> Option<String> {
        self.present.then(|| {
            String::from_utf8_unchecked(std::slice::from_raw_parts(self.data, self.length).to_vec())
        })
    }
}

/// Nullable UTF-16 code units borrowed from the original producer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BorrowedUnits {
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub data: *const u16,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub length: usize,
}
impl BorrowedUnits {
    /// Borrows the original nullable value until its enclosing synchronous call returns.
    pub fn from(value: Option<&[u16]>) -> Self {
        value.map_or(
            Self {
                present: false,
                data: std::ptr::null(),
                length: 0,
            },
            |value| Self {
                present: true,
                data: value.as_ptr(),
                length: value.len(),
            },
        )
    }
    /// Copies only the borrowed value, preserving null and its original units.
    ///
    /// # Safety
    /// Every present pointer and array must remain valid for this synchronous copy.
    pub unsafe fn owned(self) -> Option<Vec<u16>> {
        self.present
            .then(|| std::slice::from_raw_parts(self.data, self.length).to_vec())
    }
}

/// Borrowed only while the producing Notification's visitor holds its object monitor.
#[repr(C)]
pub struct BuilderApplicationInfoView {
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub package_name: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub uid: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub target_sdk: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub debuggable: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub create_timestamp: i64,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub package_generation: i64,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub data_dir: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub credential_protected_data_dir: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub device_protected_data_dir: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub default_to_device_protected_storage: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub base_resource_path: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub split_resource_paths: *const BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub split_resource_paths_len: usize,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub shared_library_files: *const BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub shared_library_files_len: usize,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub overlay_paths_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub overlay_paths: *const BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub overlay_paths_len: usize,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub base_configuration_splits_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub base_configuration_splits: *const i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub base_configuration_splits_len: usize,
}

impl BuilderApplicationInfoView {
    /// Copies only the borrowed value, preserving null and its original units.
    ///
    /// # Safety
    /// Every present pointer and array must remain valid for this synchronous copy.
    pub unsafe fn owned(&self) -> BuilderApplicationInfo {
        let required =
            |part: BorrowedBytes| unsafe { part.owned().expect("required ApplicationInfo field") };
        let split_paths =
            std::slice::from_raw_parts(self.split_resource_paths, self.split_resource_paths_len);
        let libraries =
            std::slice::from_raw_parts(self.shared_library_files, self.shared_library_files_len);
        BuilderApplicationInfo {
            package_name: required(self.package_name),
            uid: self.uid,
            target_sdk: self.target_sdk,
            debuggable: self.debuggable,
            create_timestamp: self.create_timestamp,
            package_generation: self.package_generation,
            data_dir: self.data_dir.owned(),
            credential_protected_data_dir: self.credential_protected_data_dir.owned(),
            device_protected_data_dir: self.device_protected_data_dir.owned(),
            default_to_device_protected_storage: self.default_to_device_protected_storage,
            base_resource_path: required(self.base_resource_path),
            split_resource_paths: split_paths.iter().copied().map(required).collect(),
            shared_library_files: libraries.iter().copied().map(required).collect(),
            overlay_paths: self.overlay_paths_present.then(|| {
                std::slice::from_raw_parts(self.overlay_paths, self.overlay_paths_len)
                    .iter()
                    .copied()
                    .map(|path| unsafe { path.owned() })
                    .collect()
            }),
            base_configuration_splits: self.base_configuration_splits_present.then(|| {
                std::slice::from_raw_parts(
                    self.base_configuration_splits,
                    self.base_configuration_splits_len,
                )
                .to_vec()
            }),
        }
    }
}

/// Borrows this value and its temporary arrays only through the synchronous consumer.
pub fn with_builder_info_view<T>(
    info: Option<&BuilderApplicationInfo>,
    use_view: impl FnOnce(Option<&BuilderApplicationInfoView>) -> T,
) -> T {
    let Some(info) = info else { return use_view(None) };
    let splits: Vec<_> = info
        .split_resource_paths
        .iter()
        .map(|path| BorrowedBytes::from(Some(path)))
        .collect();
    let libraries: Vec<_> = info
        .shared_library_files
        .iter()
        .map(|path| BorrowedBytes::from(Some(path)))
        .collect();
    let overlays: Option<Vec<_>> = info.overlay_paths.as_ref().map(|paths| {
        paths
            .iter()
            .map(|path| BorrowedBytes::from(path.as_deref()))
            .collect()
    });
    let view = BuilderApplicationInfoView {
        package_name: BorrowedBytes::from(Some(&info.package_name)),
        uid: info.uid,
        target_sdk: info.target_sdk,
        debuggable: info.debuggable,
        create_timestamp: info.create_timestamp,
        package_generation: info.package_generation,
        data_dir: BorrowedBytes::from(info.data_dir.as_deref()),
        credential_protected_data_dir: BorrowedBytes::from(
            info.credential_protected_data_dir.as_deref(),
        ),
        device_protected_data_dir: BorrowedBytes::from(info.device_protected_data_dir.as_deref()),
        default_to_device_protected_storage: info.default_to_device_protected_storage,
        base_resource_path: BorrowedBytes::from(Some(&info.base_resource_path)),
        split_resource_paths: splits.as_ptr(),
        split_resource_paths_len: splits.len(),
        shared_library_files: libraries.as_ptr(),
        shared_library_files_len: libraries.len(),
        overlay_paths_present: overlays.is_some(),
        overlay_paths: overlays.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
        overlay_paths_len: overlays.as_ref().map_or(0, Vec::len),
        base_configuration_splits_present: info.base_configuration_splits.is_some(),
        base_configuration_splits: info
            .base_configuration_splits
            .as_ref()
            .map_or(std::ptr::null(), Vec::as_ptr),
        base_configuration_splits_len: info.base_configuration_splits.as_ref().map_or(0, Vec::len),
    };
    use_view(Some(&view))
}

/// A read-only view valid only through one `NotificationReference` visitor invocation. Every
/// pointer is borrowed from the originating Notification object; the Binder is retained by
/// the visitor while a consumer may acquire its own reference.
#[repr(C)]
pub struct NotificationView {
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub channel_id: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub small_icon_package: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub legacy_icon: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub large_icon_package: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub large_icon_resource: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub legacy_large_icon_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub uses_standard_header: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub small_icon_resource: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub when_millis: i64,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub creation_time_millis: i64,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub flags: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub defaults: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub sound: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub audio_attributes_present: bool,
    /// Original Notification.audioAttributes object, borrowed through this view callback.
    pub audio_attributes_reference: AudioAttributesReference,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub audio_usage: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub audio_content_type: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub audio_source: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub audio_raw_flags: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub audio_stream_type: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub vibrate_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub vibrate: *const i64,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub vibrate_len: usize,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub led_argb: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub led_on_ms: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub led_off_ms: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub priority: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub ticker: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub color: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub undecorated_remote_view_known: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub undecorated_remote_view: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub remote_views_complete: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub content_view_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub big_content_view_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub heads_up_content_view_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub public_version_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub style_complete: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub messaging_style: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub extra_template_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub extra_template: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub bubble_metadata_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub extra_people_list_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub extra_people_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub content_title: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub content_title_big: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub content_text: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub extras_usage_complete: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub extras_usage_keys: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub extras_fixup_complete: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub allow_during_setup_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub allow_during_setup: bool,
    /// EXTRA_COLORIZED is retained independently of its boolean value.
    pub colorized_present: bool,
    /// Original colorization request, subject to the live notification flags.
    pub colorized: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub substitute_app_name_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub substitute_app_name: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub content_intent: *mut AIBinder,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub allowlist_token: *mut AIBinder,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub full_screen_intent: *mut AIBinder,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub all_pending_intents_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub all_pending_intents: *const *mut AIBinder,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub all_pending_intents_len: usize,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub visibility: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub progress_max: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub progress: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub progress_indeterminate: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub progress_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub progress_max_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub builder_package: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub builder_target_sdk: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub builder_application_info_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub builder_application_info: *const BuilderApplicationInfoView,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub fgs_defer_behavior: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub category: BorrowedBytes,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub group_key: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub sort_key: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub shortcut_id: BorrowedUnits,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub timeout_millis: i64,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub group_alert_behavior: i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub allow_system_generated_contextual_actions: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub action_count_present: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub action_count: usize,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub media_style: bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub has_media_session: bool,
    /// EXTRA_REDUCED_IMAGES Bundle membership from the same originating value owner.
    pub reduced_images_present: bool,
    /// The original Boolean; absence is separate, not inferred from a false value.
    pub reduced_images: bool,
    /// Original nullable EXTRA_BIG_TEXT, borrowed during this owner visitor invocation.
    pub extra_big_text: BorrowedUnits,
    /// EXTRA_SUMMARY_TEXT membership, independent of a null CharSequence value.
    pub extra_summary_text_present: bool,
    /// Original nullable EXTRA_SUMMARY_TEXT, borrowed from the same value owner.
    pub extra_summary_text: BorrowedUnits,
    /// EXTRA_TITLE_BIG membership, separate from content_title_big's nullable value.
    pub content_title_big_present: bool,
}

/// Narrow C-layout ownership lease for one Notification across Native owner DSOs. Function
/// pointers execute in the creating image, so no Rust layout, allocator or vtable is read in
/// another image. Clones and retained ActiveServices records share the original Arc object.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NotificationReference {
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub data: *const c_void,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub read_flags: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub add_flags: unsafe extern "C" fn(*const c_void, i32),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub write_flags: unsafe extern "C" fn(*const c_void, i32),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub clear_bubble_metadata: unsafe extern "C" fn(*const c_void),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub write_priority: unsafe extern "C" fn(*const c_void, i32),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub clear_small_icon: unsafe extern "C" fn(*const c_void),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub write_creation_time: unsafe extern "C" fn(*const c_void, i64),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub finish_recovered_light: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub write_builder_application_info:
        unsafe extern "C" fn(*const c_void, *const BuilderApplicationInfoView),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub remove_allow_during_setup: unsafe extern "C" fn(*const c_void),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub remove_substitute_app_name: unsafe extern "C" fn(*const c_void),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub force_deferred: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub show_immediately: unsafe extern "C" fn(*const c_void) -> bool,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub visit: unsafe extern "C" fn(
        *const c_void,
        *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const NotificationView),
    ),
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub clone_value: unsafe extern "C" fn(*const c_void, bool) -> NotificationReference,
    /// Original stable protocol field, borrowed for the documented call lifetime.
    pub prepare_marshal: unsafe extern "C" fn(*const c_void),
}

impl NotificationReference {
    /// Invokes the original one synchronous producer visitor without reading its object layout.
    ///
    /// # Safety
    /// The reference, table and every borrowed view remain live throughout this call.
    pub unsafe fn read_view<T, F: FnOnce(&NotificationView) -> T>(&self, field: F) -> T {
        struct Read<F, T> { field: Option<F>, result: Option<T> }
        unsafe extern "C" fn collect<T, F: FnOnce(&NotificationView) -> T>(
            context: *mut c_void, view: *const NotificationView) {
            let read = &mut *context.cast::<Read<F, T>>();
            read.result = Some(read.field.take().expect("one Notification visitor")(&*view));
        }
        let mut read = Read { field: Some(field), result: None };
        unsafe { (self.visit)(self.data, (&mut read as *mut Read<F, T>).cast(), collect::<T, F>); }
        read.result.expect("Notification owner must invoke its one synchronous visitor")
    }

}

/// The original Notification fields read by NotificationEntry at one producer visit.
/// This is a returned value, never a second mutable Notification or a Framework state owner.
#[derive(Clone, Debug)]
pub struct NotificationEntryFields {
    /// Actual embedded ApplicationInfo key presence, distinct from its nullable payload.
    pub builder_application_info_present: bool,
    /// The producer's current embedded ApplicationInfo value.
    pub builder_application_info: Option<BuilderApplicationInfo>,
    /// Current AudioAttributes selected by this Notification.
    pub audio_attributes: Option<AudioAttributes>,
    /// Original legacy stream type.
    pub audio_stream_type: i32,
    /// Current public flags.
    pub flags: i32,
    /// Current public priority.
    pub priority: i32,
    /// Retained original full-screen PendingIntent Binder target.
    pub full_screen_intent: Option<SpIBinder>,
}

/// Pure SDK lease over the original Notification's existing C-layout operation table.
/// All mutable fields, Builder effects and identity remain in the producing Framework.
pub struct NotificationLease(NotificationReference);
unsafe impl Send for NotificationLease {}
unsafe impl Sync for NotificationLease {}
impl NotificationLease {
    /// Adopts the one owned reference transferred by its original producer.
    ///
    /// # Safety
    /// The table and producer remain live; its data carries exactly one retained reference.
    pub unsafe fn from_owned_reference(reference: NotificationReference) -> Self { Self(reference) }
    /// Borrows the stable operation table; no producer object layout is exposed.
    pub fn as_reference(&self) -> &NotificationReference { &self.0 }
    /// Copies the reached fields at the original synchronous read point.
    pub fn snapshot(&self) -> NotificationEntryFields {
        unsafe { self.0.read_view(|view| {
            let full_screen_intent = if view.full_screen_intent.is_null() { None } else {
                AIBinder_incStrong(view.full_screen_intent);
                let result = new_spibinder(view.full_screen_intent);
                if result.is_none() { AIBinder_decStrong(view.full_screen_intent); }
                result
            };
            NotificationEntryFields {
                builder_application_info_present: view.builder_application_info_present,
                builder_application_info: view.builder_application_info.as_ref().map(|info| info.owned()),
                audio_attributes: AudioAttributes::from_borrowed_reference(view.audio_attributes_reference),
                audio_stream_type: view.audio_stream_type, flags: view.flags, priority: view.priority,
                full_screen_intent,
            }
        }) }
    }
    /// Current Notification.flags, read on its original owner.
    pub fn flags(&self) -> i32 { unsafe { (self.0.read_flags)(self.0.data) } }
    /// Original in-place priority assignment on the same adopted Notification.
    pub fn set_priority(&self, priority: i32) { unsafe { (self.0.write_priority)(self.0.data, priority) }; }
    /// Original recoverBuilder.setSmallIcon(0) operation on the adopted object.
    pub fn clear_small_icon_for_entry(&self) { unsafe { (self.0.clear_small_icon)(self.0.data) }; }
    /// Original Builder.build clock sample before its selected Context ApplicationInfo lookup.
    pub fn stamp_recovered_creation_time(&self) {
        let now = native_system_time::current_time_millis();
        unsafe { (self.0.write_creation_time)(self.0.data, now) };
    }
    /// Stores the ApplicationInfo already selected by the original Context call.
    pub fn set_builder_application_info(&self, info: &BuilderApplicationInfo) {
        with_builder_info_view(Some(info), |view| unsafe {
            (self.0.write_builder_application_info)(self.0.data, view.expect("present info"))
        });
    }
    /// Calls the original owner for the reached build/lighten operation and its actual failure.
    pub fn finish_recovered_light(&self) -> Result<(), NotificationValueError> {
        recovered_light_result(unsafe { (self.0.finish_recovered_light)(self.0.data) })
    }
}
impl Clone for NotificationLease {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data) }; Self(self.0) }
}
impl Drop for NotificationLease {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) }; }
}
impl std::fmt::Debug for NotificationLease {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("NotificationLease").field("flags", &self.flags()).finish()
    }
}

/// Decodes only the existing producer's three known Native value-boundary failures.
/// No original Throwable is inferred, recaptured or classified from these scalar tags.
pub fn recovered_light_result(result: i32) -> Result<(), NotificationValueError> {
    match result {
        0 => Ok(()),
        1 => Err(NotificationValueError::ActionPayloadUnavailable),
        2 => Err(NotificationValueError::MediaPayloadUnavailable),
        3 => Err(NotificationValueError::LegacyRemoteViewsUnavailable),
        _ => unreachable!("original Notification producer's closed failure tags"),
    }
}

/// A currently reached Notification field cannot be represented by this Native value yet.
#[derive(Debug)]
pub enum NotificationValueError {
    /// A ResourceIcon marker lacked its original package name or resource ID.
    InvalidResourceIcon,
    /// The original legacy largeIcon Bitmap has no paired value/payload producer.
    LegacyLargeIconPayloadUnavailable,
    /// writeToParcel's compatibility Icon.createWithResource for a bare legacy int is unpaired.
    LegacySmallIconPayloadUnavailable,
    /// A nonempty Notification.Action array needs its actual element value owner.
    ActionPayloadUnavailable,
    /// A styled notification or MediaSession.Token needs its actual payload owner.
    MediaPayloadUnavailable,
    /// Original nonnull BubbleMetadata has no paired Native payload owner yet.
    BubblePayloadUnavailable,
    /// Either original EXTRA_PEOPLE_LIST or EXTRA_PEOPLE is present without its value owner.
    PeoplePayloadUnavailable,
    /// Builder.build for a pre-N app would create unpaired RemoteViews in this reached path.
    LegacyRemoteViewsUnavailable,
    /// An AIDL value claimed an impossible negative non-null Action array length.
    InvalidActionCount,
    /// A nonnull typed PendingIntent reference did not carry its required Binder target.
    MissingPendingIntentTarget,
    /// The original Builder ApplicationInfo is present, but its Package/Context producer has
    /// not supplied the resource and cache fields needed by Assistant recoverBuilder.
    BuilderApplicationInfoUnavailable,
    /// A Native typed value disagrees about the original nullable Builder ApplicationInfo.
    InconsistentBuilderApplicationInfo,
    /// NMS.fixNotification cannot infer key absence from an unpaired external extras Bundle.
    FixupExtrasUnavailable,
    /// The reached AudioAttributes owner rejected an unrepresentable typed value.
    Audio(binder::Status),
}
impl std::fmt::Display for NotificationValueError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidResourceIcon => out.write_str("Notification ResourceIcon is incomplete"),
            Self::LegacyLargeIconPayloadUnavailable => out.write_str("Notification legacy largeIcon Bitmap payload is unpaired"),
            Self::LegacySmallIconPayloadUnavailable => out.write_str("Notification legacy icon resource conversion is unpaired"),
            Self::ActionPayloadUnavailable => {
                out.write_str("Notification.Action payload is not paired")
            }
            Self::MediaPayloadUnavailable => {
                out.write_str("Notification media payload is not paired")
            }
            Self::BubblePayloadUnavailable => {
                out.write_str("Notification BubbleMetadata payload is not paired")
            }
            Self::PeoplePayloadUnavailable => {
                out.write_str("Notification people extras payload is not paired")
            }
            Self::LegacyRemoteViewsUnavailable => {
                out.write_str("Notification legacy RemoteViews build is not paired")
            }
            Self::InvalidActionCount => out.write_str("Notification Action count is invalid"),
            Self::MissingPendingIntentTarget => {
                out.write_str("Notification PendingIntent target is null")
            }
            Self::BuilderApplicationInfoUnavailable => {
                out.write_str("Notification Builder ApplicationInfo payload is not paired")
            }
            Self::InconsistentBuilderApplicationInfo => {
                out.write_str("Notification Builder ApplicationInfo presence is inconsistent")
            }
            Self::FixupExtrasUnavailable => {
                out.write_str("Notification fixNotification extras are not paired")
            }
            Self::Audio(status) => write!(out, "Notification AudioAttributes: {status}"),
        }
    }
}
impl std::error::Error for NotificationValueError {}

impl NotificationValueError {
    /// Preserve an explicit Native value-boundary failure for Binder producers. This does not
    /// impersonate a Java Notification.writeToParcel exception: a nonempty unpaired payload is
    /// still P1 and must not be interpreted by its caller as a successfully delivered value.
    /// Actual upstream Binder Status/CallbackFailure is propagated by the caller without this
    /// conversion, so its original exception object and cause are not replaced here.
    pub fn into_binder_status(self) -> binder::Status {
        match self {
            Self::Audio(status) => status,
            other => {
                let code = match &other {
                    Self::LegacyLargeIconPayloadUnavailable
                    | Self::LegacySmallIconPayloadUnavailable
                    | Self::ActionPayloadUnavailable
                    | Self::MediaPayloadUnavailable
                    | Self::BubblePayloadUnavailable
                    | Self::PeoplePayloadUnavailable
                    | Self::LegacyRemoteViewsUnavailable
                    | Self::BuilderApplicationInfoUnavailable => {
                        binder::ExceptionCode::UNSUPPORTED_OPERATION
                    }
                    Self::InvalidResourceIcon
                    | Self::InvalidActionCount
                    | Self::MissingPendingIntentTarget
                    | Self::InconsistentBuilderApplicationInfo => {
                        binder::ExceptionCode::ILLEGAL_ARGUMENT
                    }
                    Self::Audio(_) => unreachable!(),
                    Self::FixupExtrasUnavailable => binder::ExceptionCode::UNSUPPORTED_OPERATION,
                };
                binder::Status::new_exception_str(code, Some(&other.to_string()))
            }
        }
    }
}
