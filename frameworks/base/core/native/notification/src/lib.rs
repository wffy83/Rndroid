// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Notification.java
// Copyright (C) 2007 The Android Open Source Project

//! The reached unstyled `android.app.Notification` value and Builder operations.
//!
//! The record is not a NotificationManager or a renderer.  Its PendingIntent field retains the
//! original IIntentSender Binder identity, which NMS and listeners receive in the parcel value.

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::SpIBinder;
use crate::native_audio_attributes::AudioAttributes;
use crate::native_uri::StringUri;
use std::ffi::c_void;
use std::fmt;
use std::sync::{Arc, Mutex};
use crate::native_notification_sdk::{BorrowedBytes, BorrowedUnits, BuilderApplicationInfoView,
    NotificationView, NotificationReference, with_builder_info_view};
pub use crate::native_notification_sdk::BuilderApplicationInfo;

// Original Notification class field, shared by all reached Notification/Channel consumers.
static AUDIO_ATTRIBUTES_DEFAULT: Mutex<Option<AudioAttributes>> = Mutex::new(None);

/// Returns one reference to the original immutable Notification default field.
/// The field is not recreated or copied into APPs that retain this descriptor.
// API: F:android.app.Notification#AUDIO_ATTRIBUTES_DEFAULT
#[no_mangle]
pub extern "C" fn native_notification_sdk_audio_attributes_default()
    -> native_audio_attributes_sdk::AudioAttributesReference {
    let mut field = AUDIO_ATTRIBUTES_DEFAULT.lock().unwrap_or_else(|error| error.into_inner());
    field.get_or_insert_with(|| AudioAttributes::from_raw_reached(5, 4, -1, 0x800)
        .expect("original Notification default literal is a reached AudioAttributes value"))
        .owned_sdk_reference()
}


/// Original `Notification.processAllowlistToken = NMS.ALLOWLIST_TOKEN` constructor assignment.
pub fn set_process_allowlist_token(mut token: SpIBinder) {
    unsafe { native_notification_set_process_allowlist_token(token.as_native_mut()) };
}

fn process_allowlist_token() -> Option<SpIBinder> {
    // The shared owner returns a new strong reference. Adopt it in this rlib client without
    // copying the static state into every system_server/APP image that links Notification.
    unsafe { new_spibinder(native_notification_get_process_allowlist_token()) }
}

mod value;
pub use value::NotificationValueError;
mod description;
mod post_getters;
pub use description::NotificationDescriptionError;
pub use post_getters::NotificationPostReadError;

/// A URI visitor's original consumer failure is not rewritten as a Notification value error.
#[derive(Debug)]
pub enum NotificationVisitError<E> {
    /// The supplied NMS visitor failed with its own original error object.
    Consumer(E),
    /// A later Notification payload has no corresponding URI value producer yet.
    Unpaired(NotificationValueError),
}

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn AIBinder_decStrong(binder: *mut AIBinder);
    fn native_notification_set_process_allowlist_token(token: *mut AIBinder);
    fn native_notification_get_process_allowlist_token() -> *mut AIBinder;
}

/// `Notification.FLAG_ONGOING_EVENT`.
pub const FLAG_ONGOING_EVENT: i32 = 0x0000_0002;
/// `Notification.FLAG_AUTO_CANCEL`.
pub const FLAG_AUTO_CANCEL: i32 = 0x0000_0010;
/// `Notification.FLAG_LOCAL_ONLY`.
pub const FLAG_LOCAL_ONLY: i32 = 0x0000_0100;
/// `Notification.FLAG_FOREGROUND_SERVICE` assigned by ActiveServices on the same object.
pub const FLAG_FOREGROUND_SERVICE: i32 = 0x0000_0040;
/// `Notification.VISIBILITY_PUBLIC`.
pub const VISIBILITY_PUBLIC: i32 = 1;
/// `Notification.VISIBILITY_PRIVATE`, the Builder default.
pub const VISIBILITY_PRIVATE: i32 = 0;
/// Original `Notification.EXTRA_TITLE` presence in the reached UsageStats keySet.
pub const EXTRAS_USAGE_TITLE: i32 = 1 << 0;
/// Original `Notification.EXTRA_TEXT` presence.
pub const EXTRAS_USAGE_TEXT: i32 = 1 << 1;
/// Original `Notification.EXTRA_BIG_TEXT` presence.
pub const EXTRAS_USAGE_BIG_TEXT: i32 = 1 << 2;
/// Original `Notification.EXTRA_PICTURE` presence.
pub const EXTRAS_USAGE_PICTURE: i32 = 1 << 3;
/// Original `Notification.EXTRA_LARGE_ICON` presence.
pub const EXTRAS_USAGE_LARGE_ICON: i32 = 1 << 4;
/// Original `Notification.EXTRA_TEXT_LINES` presence.
pub const EXTRAS_USAGE_TEXT_LINES: i32 = 1 << 5;
/// Original `Notification.EXTRA_SUB_TEXT` presence.
pub const EXTRAS_USAGE_SUB_TEXT: i32 = 1 << 6;
/// Original `Notification.EXTRA_INFO_TEXT` presence.
pub const EXTRAS_USAGE_INFO_TEXT: i32 = 1 << 7;
/// Original `Notification.EXTRA_MEDIA_SESSION` presence.
pub const EXTRAS_USAGE_MEDIA_SESSION: i32 = 1 << 8;

/// Resource Icon created by `Builder.setSmallIcon(int)` using its original Context package.
#[derive(Clone, Debug)]
pub struct ResourceIcon {
    /// Package whose Resources supply the icon.
    pub package: String,
    /// Nonzero drawable resource ID selected by the caller.
    pub resource_id: i32,
}

/// Fields actually set or subsequently read by the reached PRE_BOOT unstyled Builder path.
/// Nullable text is kept as UTF-16 until the owner-specific Binder transport.
#[derive(Clone, Debug)]
pub struct NotificationFields {
    /// Channel selected by the two-argument Builder constructor.
    pub channel_id: Option<String>,
    /// `setSmallIcon` result, distinct from the legacy `icon` integer.
    pub small_icon: Option<ResourceIcon>,
    /// Legacy public icon int, independently stored for recoverBuilder's compatibility path.
    pub legacy_icon: i32,
    /// Original nullable mLargeIcon. Only resource Icons have a paired value producer here.
    pub large_icon: Option<ResourceIcon>,
    /// Presence of the separate legacy largeIcon Bitmap; a present payload remains unpaired.
    pub legacy_large_icon_present: bool,
    /// Notification's mUsesStandardHeader, initially false, copied independently of views.
    pub uses_standard_header: bool,
    /// Caller-selected `when`; zero deliberately suppresses the displayed timestamp.
    pub when_millis: i64,
    /// `Builder.build` time, independent of `when`.
    pub creation_time_millis: i64,
    /// Original flag bits.
    pub flags: i32,
    /// Legacy defaults bitmask read by NotificationRecord before channel ranking.
    pub defaults: i32,
    /// Nullable legacy sound URI; the reached unstyled PRE_BOOT Builder leaves it null.
    pub sound: Option<StringUri>,
    /// Original default AudioAttributes value, or null if a later producer sets it so.
    pub audio_attributes: Option<AudioAttributes>,
    /// Legacy stream selection; Notification initializes STREAM_DEFAULT (-1).
    pub audio_stream_type: i32,
    /// Nullable vibration pattern; null is not an empty long array.
    pub vibrate: Option<Vec<i64>>,
    /// Legacy LED color read by NotificationRecord on construction.
    pub led_argb: i32,
    /// Legacy LED on-duration read by NotificationRecord on construction.
    pub led_on_ms: i32,
    /// Legacy LED off-duration read by NotificationRecord on construction.
    pub led_off_ms: i32,
    /// `Notification.priority`, initialized to PRIORITY_DEFAULT by its constructor.
    pub priority: i32,
    /// Original ticker CharSequence units.
    pub ticker: Option<Vec<u16>>,
    /// `setColor` result.
    pub color: i32,
    /// NotificationRecord.hasUndecoratedRemoteView over the three custom RemoteViews and
    /// Decorated* style marker. Some(false) is proved by this unstyled PRE_BOOT Builder;
    /// None means an external producer has no paired RemoteViews/style projection.
    pub undecorated_remote_view: Option<bool>,
    /// Completeness of the four references inspected by NMS.checkRemoteViews. A known
    /// absent Builder value is not inferred from the UsageStats undecorated predicate.
    pub remote_views_complete: bool,
    /// Original nullable Notification.contentView reference presence.
    pub content_view_present: bool,
    /// Original nullable Notification.bigContentView reference presence.
    pub big_content_view_present: bool,
    /// Original nullable Notification.headsUpContentView reference presence.
    pub heads_up_content_view_present: bool,
    /// Original nullable Notification.publicVersion reference presence.
    pub public_version_present: bool,
    /// Whether the original Builder style class is known, independent of its nested payload.
    pub style_complete: bool,
    /// True only for original Notification.MessagingStyle, used by Record.isConversation.
    pub messaging_style: bool,
    /// Actual extras membership for `Notification.EXTRA_TEMPLATE`. This is independent of
    /// whether `Bundle.getString` returns null, and of the Builder's active Style object.
    pub extra_template_present: bool,
    /// Nullable UTF-16 String stored under `EXTRA_TEMPLATE`; a present null key stays distinct
    /// from an absent key through cloning and the same-version Notification value transport.
    pub extra_template: Option<Vec<u16>>,
    /// Original nullable BubbleMetadata reference. This reached Builder leaves it null;
    /// a nonnull value requires its own payload owner before crossing the typed value boundary.
    pub bubble_metadata_present: bool,
    /// Actual extras membership after Builder starts with an empty Bundle. These are distinct
    /// from the nine UsageStats keys and from any Record-provided people override.
    pub extra_people_list_present: bool,
    /// Original `EXTRA_PEOPLE` membership, independently nullable from the list key.
    pub extra_people_present: bool,
    /// `EXTRA_TITLE` CharSequence units.
    pub content_title: Option<Vec<u16>>,
    /// Original nullable EXTRA_TITLE_BIG, not substituted for EXTRA_TITLE at update compare.
    pub content_title_big: Option<Vec<u16>>,
    /// Original nullable EXTRA_TEXT; absent and explicitly null both return null from getter.
    pub content_text: Option<Vec<u16>>,
    /// The original extras.keySet predicates reached by NotificationUsageStats.countApiUse.
    /// True means this Builder/typed value has a complete projection for those nine keys;
    /// unknown external Bundle producers must set false rather than silently infer absence.
    pub extras_usage_complete: bool,
    /// Presence bits, independent of nullable/empty values. This PRE_BOOT Builder initially has
    /// no extras keys and setContentTitle adds only EXTRA_TITLE.
    pub extras_usage_keys: i32,
    /// Whether the two extras inspected by NMS.fixNotification are fully represented.
    /// The reached PRE_BOOT Builder is complete; an unpaired external Bundle is not.
    pub extras_fixup_complete: bool,
    /// Nullable EXTRA_ALLOW_DURING_SETUP Boolean. Absence and a present false value both
    /// return false from Bundle.getBoolean, but retain distinct extras membership.
    pub allow_during_setup: Option<bool>,
    /// Original EXTRA_COLORIZED membership and value used by notification ranking.
    pub colorized: Option<bool>,
    /// EXTRA_SUBSTITUTE_APP_NAME membership is separate from its nullable String value.
    pub substitute_app_name_present: bool,
    /// Original nullable UTF-16 String under EXTRA_SUBSTITUTE_APP_NAME when that key exists.
    pub substitute_app_name: Option<Vec<u16>>,
    /// Nullable `contentIntent` Binder, not a fabricated URL or launch operation.
    pub content_intent: Option<SpIBinder>,
    /// Notification.mAllowlistToken; null on a locally built Notification until a receiving
    /// process applies its processAllowlistToken while unmarshalling.
    pub allowlist_token: Option<SpIBinder>,
    /// Nullable full-screen PendingIntent. Legacy pre-channel importance reads its presence,
    /// and Notification's first marshal collects its Binder alongside contentIntent.
    pub full_screen_intent: Option<SpIBinder>,
    /// Nullable original `allPendingIntents` set, populated by the first marshal that writes
    /// one of this Notification's PendingIntent fields. Null entries in a pre-existing
    /// ArraySet remain null; the first-marshal collector itself only adds real Binder objects.
    pub all_pending_intents: Option<Vec<Option<SpIBinder>>>,
    /// `VISIBILITY_PRIVATE` unless explicitly set.
    pub visibility: i32,
    /// `EXTRA_PROGRESS_MAX`.
    pub progress_max: i32,
    /// `EXTRA_PROGRESS`.
    pub progress: i32,
    /// `EXTRA_PROGRESS_INDETERMINATE`.
    pub progress_indeterminate: bool,
    /// Original extras membership needed by hasCompletedProgress, not inferred from zero.
    pub progress_present: bool,
    /// Original EXTRA_PROGRESS_MAX membership, independent of its integer value.
    pub progress_max_present: bool,
    /// `Notification.addFieldsFromContext` builder ApplicationInfo package.
    pub builder_package: String,
    /// Builder ApplicationInfo target SDK, also used by NotificationManager.fixNotification.
    pub builder_target_sdk: i32,
    /// `EXTRA_BUILDER_APPLICATION_INFO` is inserted at build; cloneLight removes that
    /// Parcelable from extras, while a full clone retains it. Native callbacks transport
    /// its reached builder identity without serializing the Java ApplicationInfo shape.
    pub builder_application_info_present: bool,
    /// The actual ApplicationInfo payload when its source has been paired. A true presence bit
    /// with no payload is an explicit Native gap, never an instruction to re-query Package.
    pub builder_application_info: Option<BuilderApplicationInfo>,
    /// `mFgsDeferBehavior`; this reached unstyled Builder leaves the Java default zero.
    pub fgs_defer_behavior: i32,
    /// Original nullable `category`, absent on PRE_BOOT's unstyled Builder.
    pub category: Option<String>,
    /// Original private group key read by SBN and NotificationRecord.
    pub group_key: Option<Vec<u16>>,
    /// Original private sort key read by SBN and NotificationRecord.
    pub sort_key: Option<Vec<u16>>,
    /// Original private shortcut ID read by NotificationRecord.
    pub shortcut_id: Option<Vec<u16>>,
    /// Original notification timeout read by NotificationRecord.
    pub timeout_millis: i64,
    /// Original grouping alert behavior, default GROUP_ALERT_ALL.
    pub group_alert_behavior: i32,
    /// Original contextual-action permission, default true.
    pub allow_system_generated_contextual_actions: bool,
    /// Original nullable `actions` length; none is distinct from an empty action array.
    pub action_count: Option<usize>,
    /// Whether EXTRA_TEMPLATE names MediaStyle or DecoratedMediaCustomViewStyle.
    pub media_style: bool,
    /// Whether EXTRA_MEDIA_SESSION contains a MediaSession.Token.
    pub has_media_session: bool,
    /// EXTRA_REDUCED_IMAGES membership and value, distinct from an absent Bundle key.
    pub reduced_images: Option<bool>,
    /// Original nullable EXTRA_BIG_TEXT value, separate from its existing membership mask.
    pub extra_big_text: Option<Vec<u16>>,
    /// Style.restoreFromExtras preserves summary membership even for an explicit null value.
    pub extra_summary_text_present: bool,
    /// Original nullable EXTRA_SUMMARY_TEXT CharSequence units.
    pub extra_summary_text: Option<Vec<u16>>,
    /// EXTRA_TITLE_BIG key membership, independent of its existing nullable title value.
    pub content_title_big_present: bool,
}

/// One mutable `Notification` object. In the original same-process INotificationManager
/// interface, `fixNotification` changes this very object and ActiveServices can retain it;
/// cloning the handle never clones its fields or PendingIntent identity. Cross-process Binder
/// still parcels a snapshot at the call boundary.
#[derive(Clone, Debug)]
pub struct Notification(Arc<Mutex<NotificationFields>>);

/// Original owner's local lease, using the canonical stable Notification protocol.
#[repr(transparent)]
pub struct NotificationLease(NotificationReference);
impl std::ops::Deref for NotificationLease {
    type Target = NotificationReference;
    fn deref(&self) -> &Self::Target { &self.0 }
}
unsafe impl Send for NotificationLease {}
unsafe impl Sync for NotificationLease {}
impl fmt::Debug for NotificationLease {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("NotificationLease")
            .field("flags", &self.flags())
            .finish()
    }
}
impl Clone for NotificationLease {
    fn clone(&self) -> Self { unsafe { (self.retain)(self.data) }; Self(self.0) }
}
impl Drop for NotificationLease {
    fn drop(&mut self) {
        unsafe { (self.release)(self.data) };
    }
}

unsafe extern "C" fn retain_notification(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<NotificationFields>>());
}
unsafe extern "C" fn release_notification(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<NotificationFields>>()));
}
unsafe fn borrowed_notification(data: *const c_void) -> Notification {
    retain_notification(data);
    Notification(Arc::from_raw(data.cast::<Mutex<NotificationFields>>()))
}
unsafe extern "C" fn read_flags(data: *const c_void) -> i32 {
    borrowed_notification(data).with_fields(|value| value.flags)
}
unsafe extern "C" fn add_flags(data: *const c_void, bits: i32) {
    borrowed_notification(data).with_fields_mut(|value| value.flags |= bits);
}
unsafe extern "C" fn write_flags(data: *const c_void, flags: i32) {
    borrowed_notification(data).with_fields_mut(|value| value.flags = flags);
}
unsafe extern "C" fn write_priority(data: *const c_void, priority: i32) {
    borrowed_notification(data).with_fields_mut(|value| value.priority = priority);
}
unsafe extern "C" fn clear_small_icon(data: *const c_void) {
    borrowed_notification(data).with_fields_mut(|value| { value.small_icon = None; value.legacy_icon = 0; });
}
unsafe extern "C" fn write_creation_time(data: *const c_void, time: i64) {
    borrowed_notification(data).with_fields_mut(|value| value.creation_time_millis = time);
}
unsafe extern "C" fn finish_recovered_light(data: *const c_void) -> i32 {
    let notification = borrowed_notification(data);
    let fields = notification.lease().snapshot();
    if fields.action_count.map_or(false, |count| count > 0) { return 1; }
    if fields.media_style || fields.has_media_session { return 2; }
    if fields.builder_target_sdk < 24 { return 3; }
    notification.with_fields_mut(|value| {
        // Builder.build clears even a previously collected non-null PendingIntent set.
        value.all_pending_intents = None;
        // NotificationEntry.lightenNotificationPayload subsequently removes the Parcelable
        // ApplicationInfo extra from this same adopted Notification object.
        value.builder_application_info_present = false;
        value.builder_application_info = None;
    });
    0
}
unsafe extern "C" fn write_builder_application_info(
    data: *const c_void,
    info: *const BuilderApplicationInfoView,
) {
    let info = (*info).owned();
    borrowed_notification(data).with_fields_mut(|value| {
        value.builder_package = info.package_name.clone();
        value.builder_target_sdk = info.target_sdk;
        value.builder_application_info_present = true;
        value.builder_application_info = Some(info);
    });
}
unsafe extern "C" fn remove_allow_during_setup(data: *const c_void) {
    borrowed_notification(data).with_fields_mut(|value| value.allow_during_setup = None);
}
unsafe extern "C" fn remove_substitute_app_name(data: *const c_void) {
    borrowed_notification(data).with_fields_mut(|value| {
        value.substitute_app_name_present = false;
        value.substitute_app_name = None;
    });
}
unsafe extern "C" fn clear_bubble_metadata(data: *const c_void) {
    borrowed_notification(data).with_fields_mut(|value| value.bubble_metadata_present = false);
}
unsafe extern "C" fn force_deferred(data: *const c_void) -> bool {
    borrowed_notification(data).is_foreground_display_force_deferred()
}
unsafe extern "C" fn show_immediately(data: *const c_void) -> bool {
    borrowed_notification(data).should_show_foreground_immediately()
}
unsafe extern "C" fn clone_notification_value(
    data: *const c_void,
    heavy: bool,
) -> NotificationReference {
    let mut fields = borrowed_notification(data).with_fields(Clone::clone);
    // cloneInto does not copy this non-parceled Builder/header state into its new value.
    fields.uses_standard_header = false;
    if fields
        .all_pending_intents
        .as_ref()
        .map_or(false, Vec::is_empty)
    {
        // cloneInto only allocates the destination ArraySet for a nonempty source set.
        fields.all_pending_intents = None;
    }
    if !heavy {
        fields.large_icon = None;
        fields.legacy_large_icon_present = false;
        fields.extras_usage_keys &= !EXTRAS_USAGE_LARGE_ICON;
        // Notification.lightenPayload removes Parcelable extras, including the Builder's
        // ApplicationInfo. All admitted PRE_BOOT extras otherwise hold scalar/text values.
        fields.builder_application_info_present = false;
        fields.builder_application_info = None;
    }
    Notification(Arc::new(Mutex::new(fields))).lease().into_reference()
}
unsafe extern "C" fn prepare_notification_marshal(data: *const c_void) {
    borrowed_notification(data).with_fields_mut(|fields| {
        // Notification.writeToParcel installs its PendingIntent marshal listener only when
        // allPendingIntents is null. Preserve the original order and ArraySet identity of the
        // represented content/full-screen PendingIntents; an absent pair leaves the set null.
        if fields.all_pending_intents.is_none() {
            let mut collected = Vec::new();
            if let Some(intent) = fields.content_intent.as_ref() {
                collected.push(Some(intent.clone()));
            }
            if let Some(intent) = fields.full_screen_intent.as_ref() {
                if !collected
                    .iter()
                    .flatten()
                    .any(|existing| existing == intent)
                {
                    collected.push(Some(intent.clone()));
                }
            }
            if !collected.is_empty() {
                fields.all_pending_intents = Some(collected);
            }
        }
    });
}
unsafe extern "C" fn visit_notification(
    data: *const c_void,
    context: *mut c_void,
    visitor: unsafe extern "C" fn(*mut c_void, *const NotificationView),
) {
    let notification = borrowed_notification(data);
    notification.with_fields(|value| {
        let mut content_intent = value.content_intent.clone();
        let mut allowlist_token = value.allowlist_token.clone();
        let mut full_screen_intent = value.full_screen_intent.clone();
        let mut pending_intents = value.all_pending_intents.clone().unwrap_or_default();
        let pending_intent_ptrs: Vec<*mut AIBinder> = pending_intents
            .iter_mut()
            .map(|binder| {
                binder
                    .as_mut()
                    .map_or(std::ptr::null_mut(), |binder| binder.as_native_mut())
            })
            .collect();
        with_builder_info_view(value.builder_application_info.as_ref(), |builder_info| {
            let view = NotificationView {
                channel_id: BorrowedBytes::from(value.channel_id.as_deref()),
                legacy_icon: value.legacy_icon,
                large_icon_package: BorrowedBytes::from(value.large_icon.as_ref().map(|icon| icon.package.as_str())),
                large_icon_resource: value.large_icon.as_ref().map_or(0, |icon| icon.resource_id),
                legacy_large_icon_present: value.legacy_large_icon_present,
                uses_standard_header: value.uses_standard_header,
                small_icon_package: BorrowedBytes::from(
                    value.small_icon.as_ref().map(|icon| icon.package.as_str()),
                ),
                small_icon_resource: value.small_icon.as_ref().map_or(0, |icon| icon.resource_id),
                when_millis: value.when_millis,
                creation_time_millis: value.creation_time_millis,
                flags: value.flags,
                defaults: value.defaults,
                sound: BorrowedUnits::from(value.sound.as_ref().map(StringUri::as_utf16)),
                audio_attributes_present: value.audio_attributes.is_some(),
                audio_attributes_reference: value.audio_attributes.as_ref().map_or(
                    native_audio_attributes_sdk::AudioAttributesReference::ABSENT,
                    AudioAttributes::as_sdk_reference),
                audio_usage: value
                    .audio_attributes
                    .as_ref()
                    .map_or(0, AudioAttributes::usage),
                audio_content_type: value
                    .audio_attributes
                    .as_ref()
                    .map_or(0, AudioAttributes::content_type),
                audio_source: value
                    .audio_attributes
                    .as_ref()
                    .map_or(0, AudioAttributes::source),
                audio_raw_flags: value
                    .audio_attributes
                    .as_ref()
                    .map_or(0, AudioAttributes::raw_flags),
                audio_stream_type: value.audio_stream_type,
                vibrate_present: value.vibrate.is_some(),
                vibrate: value.vibrate.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
                vibrate_len: value.vibrate.as_ref().map_or(0, Vec::len),
                led_argb: value.led_argb,
                led_on_ms: value.led_on_ms,
                led_off_ms: value.led_off_ms,
                priority: value.priority,
                ticker: BorrowedUnits::from(value.ticker.as_deref()),
                color: value.color,
                undecorated_remote_view_known: value.undecorated_remote_view.is_some(),
                undecorated_remote_view: value.undecorated_remote_view.unwrap_or(false),
                remote_views_complete: value.remote_views_complete,
                content_view_present: value.content_view_present,
                big_content_view_present: value.big_content_view_present,
                heads_up_content_view_present: value.heads_up_content_view_present,
                public_version_present: value.public_version_present,
                style_complete: value.style_complete,
                messaging_style: value.messaging_style,
                extra_template_present: value.extra_template_present,
                extra_template: BorrowedUnits::from(value.extra_template.as_deref()),
                bubble_metadata_present: value.bubble_metadata_present,
                extra_people_list_present: value.extra_people_list_present,
                extra_people_present: value.extra_people_present,
                content_title: BorrowedUnits::from(value.content_title.as_deref()),
                content_title_big: BorrowedUnits::from(value.content_title_big.as_deref()),
                content_text: BorrowedUnits::from(value.content_text.as_deref()),
                extras_usage_complete: value.extras_usage_complete,
                extras_usage_keys: value.extras_usage_keys,
                extras_fixup_complete: value.extras_fixup_complete,
                allow_during_setup_present: value.allow_during_setup.is_some(),
                allow_during_setup: value.allow_during_setup.unwrap_or(false),
                colorized_present: value.colorized.is_some(),
                colorized: value.colorized.unwrap_or(false),
                substitute_app_name_present: value.substitute_app_name_present,
                substitute_app_name: BorrowedUnits::from(value.substitute_app_name.as_deref()),
                content_intent: content_intent
                    .as_mut()
                    .map_or(std::ptr::null_mut(), |binder| binder.as_native_mut()),
                allowlist_token: allowlist_token
                    .as_mut()
                    .map_or(std::ptr::null_mut(), |binder| binder.as_native_mut()),
                full_screen_intent: full_screen_intent
                    .as_mut()
                    .map_or(std::ptr::null_mut(), |binder| binder.as_native_mut()),
                all_pending_intents_present: value.all_pending_intents.is_some(),
                all_pending_intents: pending_intent_ptrs.as_ptr(),
                all_pending_intents_len: pending_intent_ptrs.len(),
                visibility: value.visibility,
                progress_max: value.progress_max,
                progress: value.progress,
                progress_indeterminate: value.progress_indeterminate,
                progress_present: value.progress_present,
                progress_max_present: value.progress_max_present,
                builder_package: BorrowedBytes::from(Some(&value.builder_package)),
                builder_target_sdk: value.builder_target_sdk,
                builder_application_info_present: value.builder_application_info_present,
                builder_application_info: builder_info.map_or(std::ptr::null(), |view| view),
                fgs_defer_behavior: value.fgs_defer_behavior,
                category: BorrowedBytes::from(value.category.as_deref()),
                group_key: BorrowedUnits::from(value.group_key.as_deref()),
                sort_key: BorrowedUnits::from(value.sort_key.as_deref()),
                shortcut_id: BorrowedUnits::from(value.shortcut_id.as_deref()),
                timeout_millis: value.timeout_millis,
                group_alert_behavior: value.group_alert_behavior,
                allow_system_generated_contextual_actions: value
                    .allow_system_generated_contextual_actions,
                action_count_present: value.action_count.is_some(),
                action_count: value.action_count.unwrap_or(0),
                media_style: value.media_style,
                has_media_session: value.has_media_session,
                reduced_images_present: value.reduced_images.is_some(),
                reduced_images: value.reduced_images.unwrap_or(false),
                extra_big_text: BorrowedUnits::from(value.extra_big_text.as_deref()),
                extra_summary_text_present: value.extra_summary_text_present,
                extra_summary_text: BorrowedUnits::from(value.extra_summary_text.as_deref()),
                content_title_big_present: value.content_title_big_present,
            };
            visitor(context, &view);
        });
    });
}

// Each request is evaluated against the same live owner object at its original getter point.
// This reuses the existing visitor/collector ABI; it is neither a marshal nor a full snapshot.
enum LeaseLogRead {
    ChannelId(Option<String>),
    Group(Option<Vec<u16>>),
    GroupSummary(bool),
    Category(Option<String>),
    Template(Option<Vec<u16>>),
    PeopleListPresent(bool),
}

impl NotificationLease {
    /// Transfers this owned lease's canonical table without copying its Notification object.
    pub fn into_reference(self) -> NotificationReference {
        let reference = self.0;
        std::mem::forget(self);
        reference
    }
    /// Adopts a canonical reference returned by the original producer.
    ///
    /// # Safety
    /// The table owns one live original Notification reference and the producer stays loaded.
    pub unsafe fn from_owned_reference(reference: NotificationReference) -> Self { Self(reference) }
    /// Retains the same original Notification for a pure SDK consumer.
    pub fn sdk_reference(&self) -> NotificationReference { self.clone().into_reference() }

    fn read_log_field(&self, mut read: LeaseLogRead) -> LeaseLogRead {
        self.read_view(|view| unsafe {
            match &mut read {
                LeaseLogRead::ChannelId(value) => *value = view.channel_id.owned(),
                LeaseLogRead::Group(value) => *value = view.group_key.owned(),
                LeaseLogRead::GroupSummary(value) =>
                    *value = view.group_key.present && view.flags & 0x0000_0200 != 0,
                LeaseLogRead::Category(value) => *value = view.category.owned(),
                LeaseLogRead::Template(value) => *value = view.extra_template.owned(),
                LeaseLogRead::PeopleListPresent(value) => *value = view.extra_people_list_present,
            }
        });
        read
    }

    /// `Notification.getChannelId()` from the same retained object at the caller's read point.
    /// The existing owner visitor copies only this string into the result; no second channel
    /// cache or new cross-image C operation is introduced.
    pub fn channel_id(&self) -> Option<String> {
        match self.read_log_field(LeaseLogRead::ChannelId(None)) {
            LeaseLogRead::ChannelId(value) => value,
            _ => unreachable!("Notification getter request is unchanged"),
        }
    }

    /// Notification.getGroup from this same live object, not SBN's cached group-key inputs.
    pub fn group(&self) -> Option<Vec<u16>> {
        match self.read_log_field(LeaseLogRead::Group(None)) {
            LeaseLogRead::Group(value) => value,
            _ => unreachable!("Notification getter request is unchanged"),
        }
    }

    /// Notification.isGroupSummary requires its app group and FLAG_GROUP_SUMMARY bit.
    pub fn is_group_summary(&self) -> bool {
        match self.read_log_field(LeaseLogRead::GroupSummary(false)) {
            LeaseLogRead::GroupSummary(value) => value,
            _ => unreachable!("Notification getter request is unchanged"),
        }
    }

    /// The original nullable category field read at the current consumer's getter point.
    pub fn category(&self) -> Option<String> {
        match self.read_log_field(LeaseLogRead::Category(None)) {
            LeaseLogRead::Category(value) => value,
            _ => unreachable!("Notification getter request is unchanged"),
        }
    }

    /// Nullable EXTRA_TEMPLATE String. A present-null key remains null; UTF-16 is not decoded.
    pub fn extra_template_for_log(&self) -> Option<Vec<u16>> {
        match self.read_log_field(LeaseLogRead::Template(None)) {
            LeaseLogRead::Template(value) => value,
            _ => unreachable!("Notification getter request is unchanged"),
        }
    }

    /// The original typed Person-list size when available. Membership alone cannot decide
    /// whether that list is null, empty or nonempty, so a present unpaired payload is explicit
    /// P1 at this read point. The unrelated legacy EXTRA_PEOPLE key is not inspected here.
    pub fn people_count_for_log(&self) -> Result<Option<i32>, NotificationValueError> {
        match self.read_log_field(LeaseLogRead::PeopleListPresent(false)) {
            LeaseLogRead::PeopleListPresent(false) => Ok(None),
            LeaseLogRead::PeopleListPresent(true) => Err(NotificationValueError::PeoplePayloadUnavailable),
            _ => unreachable!("Notification getter request is unchanged"),
        }
    }

    /// Current flags, read from the originating Notification object.
    pub fn flags(&self) -> i32 {
        unsafe { (self.read_flags)(self.data) }
    }
    /// Original in-place bitwise `flags |= bits` on the same object.
    pub fn or_flags(&self, bits: i32) {
        unsafe { (self.add_flags)(self.data, bits) };
    }
    /// Original in-place assignment used by NMS `fixNotification` after bit masking.
    pub fn set_flags(&self, flags: i32) {
        unsafe { (self.write_flags)(self.data, flags) };
    }
    /// BubbleExtractor's separate `setBubbleMetadata(null)` statement on this same object.
    /// A nonnull unpaired metadata payload cannot cross the current Native value boundary;
    /// the reached Builder has a real null reference, so this is a no-op for its first post.
    pub fn clear_bubble_metadata(&self) {
        unsafe { (self.clear_bubble_metadata)(self.data) };
    }
    /// NotificationRecord.calculateInitialImportance's in-place FLAG_HIGH_PRIORITY write.
    pub fn set_priority(&self, priority: i32) {
        unsafe { (self.write_priority)(self.data, priority) };
    }
    /// `Builder.recoverBuilder(...).setSmallIcon(0)` mutates the adopted Notification itself.
    pub fn clear_small_icon_for_entry(&self) {
        unsafe { (self.clear_small_icon)(self.data) };
    }
    /// `Builder.build` samples creation time before querying its selected Context ApplicationInfo.
    pub fn stamp_recovered_creation_time(&self) {
        let now = native_system_time::current_time_millis();
        unsafe { (self.write_creation_time)(self.data, now) };
    }
    /// Finish the reached unstyled NotificationEntry build/lighten sequence on the same object.
    /// The caller must first execute its selected Context resource reads and ApplicationInfo
    /// lookup at the original times; this operation neither substitutes a Context nor re-queries.
    pub fn finish_recovered_light(&self) -> Result<(), NotificationValueError> {
        crate::native_notification_sdk::recovered_light_result(unsafe { (self.finish_recovered_light)(self.data) })
    }
    /// NMS `fixNotification` stores the already obtained ApplicationInfo on this exact object.
    /// The borrowed C view is deep-copied by the producing Notification owner before return.
    pub fn set_builder_application_info(&self, info: &BuilderApplicationInfo) {
        with_builder_info_view(Some(info), |view| unsafe {
            (self.write_builder_application_info)(self.data, view.expect("present info"))
        });
    }
    /// Original Bundle.getBoolean(EXTRA_ALLOW_DURING_SETUP, false) at fixNotification's
    /// first permission check. Unknown external extras cannot be interpreted as absent.
    pub fn allow_during_setup_for_fixup(&self) -> Result<bool, NotificationValueError> {
        let fields = self.snapshot();
        if !fields.extras_fixup_complete {
            return Err(NotificationValueError::FixupExtrasUnavailable);
        }
        Ok(fields.allow_during_setup.unwrap_or(false))
    }
    /// Original extras.containsKey(EXTRA_SUBSTITUTE_APP_NAME), evaluated later than the
    /// allow-during-setup branch and against the same Notification object.
    pub fn has_substitute_app_name_for_fixup(&self) -> Result<bool, NotificationValueError> {
        let fields = self.snapshot();
        if !fields.extras_fixup_complete {
            return Err(NotificationValueError::FixupExtrasUnavailable);
        }
        Ok(fields.substitute_app_name_present)
    }
    /// Original extras.remove(EXTRA_ALLOW_DURING_SETUP) after NMS's permission denial;
    /// mutates the same Notification instance retained by enqueue and listener delivery.
    pub fn remove_allow_during_setup_for_fixup(&self) {
        unsafe { (self.remove_allow_during_setup)(self.data) };
    }
    /// Original extras.remove(EXTRA_SUBSTITUTE_APP_NAME) after its separate permission denial;
    /// a present-null String key is removed as well.
    pub fn remove_substitute_app_name_for_fixup(&self) {
        unsafe { (self.remove_substitute_app_name)(self.data) };
    }
    /// Original `isForegroundDisplayForceDeferred` on the retained object.
    pub fn is_foreground_display_force_deferred(&self) -> bool {
        unsafe { (self.force_deferred)(self.data) }
    }
    /// Original `shouldShowForegroundImmediately` on the retained object.
    pub fn should_show_foreground_immediately(&self) -> bool {
        unsafe { (self.show_immediately)(self.data) }
    }
    /// `Notification.cloneInto(new Notification(), heavy)` creates a distinct mutable object;
    /// PendingIntent Binder identities are retained. `heavy=false` applies lightenPayload.
    pub fn clone_value(&self, heavy: bool) -> NotificationLease {
        Self(unsafe { (self.clone_value)(self.data, heavy) })
    }
    /// Execute the first-marshal PendingIntent listener's retained-set side effect before
    /// projecting the outgoing Native value. This does not mutate a pre-existing set.
    pub fn prepare_marshal(&self) {
        unsafe { (self.prepare_marshal)(self.data) }
    }
    // Both selected live-field reads and snapshot conversion use the existing synchronous
    // visitor. Only this consumer interprets its Rust slot; the producer borrows the stable
    // NotificationView and invokes the unchanged callback protocol exactly once.
    pub(in crate::native_notification) fn read_view<T, F: FnOnce(&NotificationView) -> T>(&self, field: F) -> T {
        unsafe { self.0.read_view(field) }
    }

    /// Materialize one consistent field snapshot in the consuming image. This is only for
    /// reading/parcelling; mutating the original always goes through the lease operations.
    pub fn snapshot(&self) -> NotificationFields {
        self.read_view(|view| unsafe {
            let content_intent = if view.content_intent.is_null() {
                None
            } else {
                AIBinder_incStrong(view.content_intent);
                let result = new_spibinder(view.content_intent);
                if result.is_none() {
                    AIBinder_decStrong(view.content_intent);
                }
                result
            };
            let allowlist_token = if view.allowlist_token.is_null() {
                None
            } else {
                AIBinder_incStrong(view.allowlist_token);
                let result = new_spibinder(view.allowlist_token);
                if result.is_none() {
                    AIBinder_decStrong(view.allowlist_token);
                }
                result
            };
            let full_screen_intent = if view.full_screen_intent.is_null() {
                None
            } else {
                AIBinder_incStrong(view.full_screen_intent);
                let result = new_spibinder(view.full_screen_intent);
                if result.is_none() {
                    AIBinder_decStrong(view.full_screen_intent);
                }
                result
            };
            let all_pending_intents = if view.all_pending_intents_present {
                let pointers = std::slice::from_raw_parts(
                    view.all_pending_intents,
                    view.all_pending_intents_len,
                );
                Some(
                    pointers
                        .iter()
                        .map(|pointer| {
                            if (*pointer).is_null() {
                                return None;
                            }
                            AIBinder_incStrong(*pointer);
                            Some(new_spibinder(*pointer).expect("retained PendingIntent Binder"))
                        })
                        .collect(),
                )
            } else {
                None
            };
            NotificationFields {
                channel_id: view.channel_id.owned(),
                small_icon: view.small_icon_package.owned().map(|package| ResourceIcon {
                    package,
                    resource_id: view.small_icon_resource,
                }),
                legacy_icon: view.legacy_icon,
                large_icon: view.large_icon_package.owned().map(|package| ResourceIcon {
                    package, resource_id: view.large_icon_resource }),
                legacy_large_icon_present: view.legacy_large_icon_present,
                uses_standard_header: view.uses_standard_header,
                when_millis: view.when_millis,
                creation_time_millis: view.creation_time_millis,
                flags: view.flags,
                defaults: view.defaults,
                sound: view.sound.owned().map(StringUri::parse_utf16),
                audio_attributes: (!view.audio_attributes_reference.data.is_null()).then(|| {
                    AudioAttributes::from_borrowed_reference(view.audio_attributes_reference)
                }),
                audio_stream_type: view.audio_stream_type,
                vibrate: view
                    .vibrate_present
                    .then(|| std::slice::from_raw_parts(view.vibrate, view.vibrate_len).to_vec()),
                led_argb: view.led_argb,
                led_on_ms: view.led_on_ms,
                led_off_ms: view.led_off_ms,
                priority: view.priority,
                ticker: view.ticker.owned(),
                color: view.color,
                undecorated_remote_view: view
                    .undecorated_remote_view_known
                    .then_some(view.undecorated_remote_view),
                remote_views_complete: view.remote_views_complete,
                content_view_present: view.content_view_present,
                big_content_view_present: view.big_content_view_present,
                heads_up_content_view_present: view.heads_up_content_view_present,
                public_version_present: view.public_version_present,
                style_complete: view.style_complete,
                messaging_style: view.messaging_style,
                extra_template_present: view.extra_template_present,
                extra_template: view.extra_template.owned(),
                bubble_metadata_present: view.bubble_metadata_present,
                extra_people_list_present: view.extra_people_list_present,
                extra_people_present: view.extra_people_present,
                content_title: view.content_title.owned(),
                content_title_big: view.content_title_big.owned(),
                content_text: view.content_text.owned(),
                extras_usage_complete: view.extras_usage_complete,
                extras_usage_keys: view.extras_usage_keys,
                extras_fixup_complete: view.extras_fixup_complete,
                allow_during_setup: view
                    .allow_during_setup_present
                    .then_some(view.allow_during_setup),
                colorized: view.colorized_present.then_some(view.colorized),
                substitute_app_name_present: view.substitute_app_name_present,
                substitute_app_name: view.substitute_app_name.owned(),
                content_intent,
                allowlist_token,
                full_screen_intent,
                all_pending_intents,
                visibility: view.visibility,
                progress_max: view.progress_max,
                progress: view.progress,
                progress_indeterminate: view.progress_indeterminate,
                progress_present: view.progress_present,
                progress_max_present: view.progress_max_present,
                builder_package: view
                    .builder_package
                    .owned()
                    .expect("Notification Builder package is non-null"),
                builder_target_sdk: view.builder_target_sdk,
                builder_application_info_present: view.builder_application_info_present,
                builder_application_info: if view.builder_application_info.is_null() {
                    None
                } else {
                    Some((*view.builder_application_info).owned())
                },
                fgs_defer_behavior: view.fgs_defer_behavior,
                category: view.category.owned(),
                group_key: view.group_key.owned(),
                sort_key: view.sort_key.owned(),
                shortcut_id: view.shortcut_id.owned(),
                timeout_millis: view.timeout_millis,
                group_alert_behavior: view.group_alert_behavior,
                allow_system_generated_contextual_actions: view
                    .allow_system_generated_contextual_actions,
                action_count: view.action_count_present.then_some(view.action_count),
                media_style: view.media_style,
                has_media_session: view.has_media_session,
                reduced_images: view.reduced_images_present.then_some(view.reduced_images),
                extra_big_text: view.extra_big_text.owned(),
                extra_summary_text_present: view.extra_summary_text_present,
                extra_summary_text: view.extra_summary_text.owned(),
                content_title_big_present: view.content_title_big_present,
            }
        })
    }

    /// Original Notification.visitUris order for the currently reached unstyled value: after
    /// absent publicVersion, deliver the nullable legacy sound first, then examine icon,
    /// actions and extras. ResourceIcon has no URI. The PRE_BOOT extras carry only scalar/text
    /// values; a later URI-bearing Action/style producer must be paired before claiming its
    /// visitor complete. The caller still runs this visitor before Channel.sound handling.
    pub fn visit_uris<E>(
        &self,
        mut visitor: impl FnMut(Option<&StringUri>) -> Result<(), E>,
    ) -> Result<(), NotificationVisitError<E>> {
        let fields = self.snapshot();
        visitor(fields.sound.as_ref()).map_err(NotificationVisitError::Consumer)?;
        if fields.action_count.map_or(false, |count| count > 0) {
            return Err(NotificationVisitError::Unpaired(
                NotificationValueError::ActionPayloadUnavailable,
            ));
        }
        if fields.media_style || fields.has_media_session {
            return Err(NotificationVisitError::Unpaired(
                NotificationValueError::MediaPayloadUnavailable,
            ));
        }
        Ok(())
    }
}

impl Notification {
    /// Retain the exact object through owner-specific C ABI calls in another image.
    pub fn lease(&self) -> NotificationLease {
        NotificationLease(NotificationReference {
            data: Arc::into_raw(self.0.clone()).cast(),
            retain: retain_notification,
            release: release_notification,
            read_flags,
            add_flags,
            write_flags,
            clear_bubble_metadata,
            write_priority,
            clear_small_icon,
            write_creation_time,
            finish_recovered_light,
            write_builder_application_info,
            remove_allow_during_setup,
            remove_substitute_app_name,
            force_deferred,
            show_immediately,
            visit: visit_notification,
            clone_value: clone_notification_value,
            prepare_marshal: prepare_notification_marshal,
        })
    }

    /// Borrow the original fields under this object's monitor for a value projection.
    pub fn with_fields<T>(&self, read: impl FnOnce(&NotificationFields) -> T) -> T {
        read(
            &self
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    /// Apply a local Binder owner's in-place mutation to the original object.
    pub fn with_fields_mut<T>(&self, write: impl FnOnce(&mut NotificationFields) -> T) -> T {
        write(
            &mut self
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    /// Original `isForegroundDisplayForceDeferred`, not a policy decision in AMS.
    pub fn is_foreground_display_force_deferred(&self) -> bool {
        self.with_fields(|value| value.fgs_defer_behavior == 2)
    }

    /// Original `shouldShowForegroundImmediately` over the notification's retained content.
    /// The admitted PRE_BOOT Builder supplies the genuine absent style/session/category/actions
    /// state; later setters must update these fields before their own notifications use this.
    pub fn should_show_foreground_immediately(&self) -> bool {
        self.with_fields(|value| {
            if value.fgs_defer_behavior == 1 {
                return true;
            }
            if value.fgs_defer_behavior == 2 {
                return false;
            }
            value.media_style && value.has_media_session
                || matches!(value.category.as_deref(), Some("call" | "navigation"))
                || value.action_count.map_or(false, |count| count > 0)
        })
    }
}

/// The original Builder retains Context only until build.  Its two constructor resource reads
/// are supplied in evaluation order by the caller's same Context, without a new resource cache.
pub struct Builder<IconState = NoLargeIcon> {
    value: NotificationFields,
    _tint_action_buttons: bool,
    _night_mode: bool,
    big_text_style: bool,
    _icon_state: std::marker::PhantomData<IconState>,
}

/// The original Builder before a nonnull large resource Icon is assigned.
pub struct NoLargeIcon;
/// A nonnull large resource Icon requires the original build-suffix dimension read.
pub struct ResourceLargeIcon;

impl Builder {
    /// Constructor after `config_tintNotificationActionButtons`, `config_enableNightMode`,
    /// Context Configuration and ApplicationInfo have been read from the supplied Context.
    pub fn new(
        channel_id: &str,
        context_package: String,
        target_sdk: i32,
        tint_action_buttons: bool,
        night_mode: bool,
    ) -> Self {
        Self {
            value: NotificationFields {
                channel_id: Some(channel_id.to_owned()),
                small_icon: None,
                legacy_icon: 0,
                large_icon: None,
                legacy_large_icon_present: false,
                uses_standard_header: false,
                when_millis: native_system_time::current_time_millis(),
                creation_time_millis: 0,
                flags: 0,
                defaults: 0,
                sound: None,
                audio_attributes: Some(AudioAttributes::notification_default()),
                audio_stream_type: -1,
                vibrate: None,
                led_argb: 0,
                led_on_ms: 0,
                led_off_ms: 0,
                priority: 0,
                ticker: None,
                color: 0,
                undecorated_remote_view: Some(false),
                remote_views_complete: true,
                content_view_present: false,
                big_content_view_present: false,
                heads_up_content_view_present: false,
                public_version_present: false,
                style_complete: true,
                messaging_style: false,
                extra_template_present: false,
                extra_template: None,
                bubble_metadata_present: false,
                extra_people_list_present: false,
                extra_people_present: false,
                content_title: None,
                content_title_big: None,
                content_text: None,
                extras_usage_complete: true,
                extras_usage_keys: 0,
                extras_fixup_complete: true,
                allow_during_setup: None,
                colorized: None,
                substitute_app_name_present: false,
                substitute_app_name: None,
                content_intent: None,
                allowlist_token: None,
                full_screen_intent: None,
                all_pending_intents: None,
                visibility: VISIBILITY_PRIVATE,
                progress_max: 0,
                progress: 0,
                progress_indeterminate: false,
                progress_present: false,
                progress_max_present: false,
                builder_package: context_package,
                builder_target_sdk: target_sdk,
                builder_application_info_present: true,
                builder_application_info: None,
                fgs_defer_behavior: 0,
                category: None,
                group_key: None,
                sort_key: None,
                shortcut_id: None,
                timeout_millis: 0,
                group_alert_behavior: 0,
                allow_system_generated_contextual_actions: true,
                action_count: None,
                media_style: false,
                has_media_session: false,
                reduced_images: None,
                extra_big_text: None,
                extra_summary_text_present: false,
                extra_summary_text: None,
                content_title_big_present: false,
            },
            _tint_action_buttons: tint_action_buttons,
            _night_mode: night_mode,
            big_text_style: false,
            _icon_state: std::marker::PhantomData,
        }
    }
}

impl<IconState> Builder<IconState> {

    /// `setSmallIcon(int)` creates a resource Icon using the same Context package.
    pub fn small_icon(mut self, resource_id: i32) -> Self {
        self.value.legacy_icon = resource_id;
        self.value.small_icon = (resource_id != 0).then(|| ResourceIcon {
            package: self.value.builder_package.clone(),
            resource_id,
        });
        self
    }
    /// `setWhen` does not change the later creation timestamp.
    pub fn when(mut self, when_millis: i64) -> Self {
        self.value.when_millis = when_millis;
        self
    }
    /// `setOngoing` changes only `FLAG_ONGOING_EVENT`.
    pub fn ongoing(mut self, ongoing: bool) -> Self {
        if ongoing {
            self.value.flags |= FLAG_ONGOING_EVENT;
        } else {
            self.value.flags &= !FLAG_ONGOING_EVENT;
        }
        self
    }
    /// `setAutoCancel` changes only its original flag, including repeated setter calls.
    pub fn auto_cancel(mut self, auto_cancel: bool) -> Self {
        if auto_cancel { self.value.flags |= FLAG_AUTO_CANCEL; }
        else { self.value.flags &= !FLAG_AUTO_CANCEL; }
        self
    }
    /// `setLocalOnly` retains the original notification delivery flag.
    pub fn local_only(mut self, local_only: bool) -> Self {
        if local_only { self.value.flags |= FLAG_LOCAL_ONLY; }
        else { self.value.flags &= !FLAG_LOCAL_ONLY; }
        self
    }
    /// Icon.createWithResource(Context, id) followed by setLargeIcon(Icon). The actual
    /// resource Icon and its extras membership are retained, not a rendered Bitmap copy.
    pub fn large_icon_resource(mut self, resource_id: i32) -> Builder<ResourceLargeIcon> {
        self.value.large_icon = Some(ResourceIcon {
            package: self.value.builder_package.clone(), resource_id,
        });
        self.value.extras_usage_keys |= EXTRAS_USAGE_LARGE_ICON;
        Builder {
            value: self.value,
            _tint_action_buttons: self._tint_action_buttons,
            _night_mode: self._night_mode,
            big_text_style: self.big_text_style,
            _icon_state: std::marker::PhantomData,
        }
    }
    /// `setTicker` retains the CharSequence's UTF-16 code units.
    pub fn ticker(mut self, title: Vec<u16>) -> Self {
        self.value.ticker = Some(title);
        self
    }
    /// `setColor` stores the resolved Context color, not its resource ID.
    pub fn color(mut self, color: i32) -> Self {
        self.value.color = color;
        self
    }
    /// `setContentTitle` stores the original `EXTRA_TITLE` value.
    pub fn content_title(mut self, mut title: Vec<u16>) -> Self {
        title.truncate(1024); // safeCharSequence on this concrete String input.
        self.value.content_title = Some(title);
        self.value.extras_usage_keys |= EXTRAS_USAGE_TITLE;
        self
    }
    /// `setContentText` retains the original CharSequence units and key membership.
    pub fn content_text(mut self, mut text: Vec<u16>) -> Self {
        text.truncate(1024);
        self.value.content_text = Some(text);
        self.value.extras_usage_keys |= EXTRAS_USAGE_TEXT;
        self
    }
    /// The selected addExtras Bundle contains this one original String key. Build's merge
    /// does not conflict with any generated Builder key on this path.
    pub fn substitute_app_name(mut self, name: Vec<u16>) -> Self {
        self.value.substitute_app_name_present = true;
        self.value.substitute_app_name = Some(name);
        self
    }
    /// setStyle(new BigTextStyle()). No bigText/title/summary setter was called: the default
    /// mBigText remains null, distinct from substituting the notification's content text.
    pub fn big_text_style(mut self) -> Self {
        self.big_text_style = true;
        self.value.extra_big_text = None;
        self
    }
    /// Original setStyle(new BigTextStyle().bigText(text)). This Builder is not published
    /// while mutable; build writes the same supplied String under EXTRA_BIG_TEXT.
    pub fn big_text_style_with_text(mut self, mut text: Option<Vec<u16>>) -> Self {
        self.big_text_style = true;
        if let Some(text) = text.as_mut() { text.truncate(1024); }
        self.value.extra_big_text = text;
        self
    }
    /// Original setOnlyAlertOnce toggles only FLAG_ONLY_ALERT_ONCE.
    pub fn only_alert_once(mut self, value: bool) -> Self {
        if value { self.value.flags |= 0x8; } else { self.value.flags &= !0x8; }
        self
    }
    /// Original setTimeoutAfter stores the raw duration without validation.
    pub fn timeout_after(mut self, timeout: i64) -> Self {
        self.value.timeout_millis = timeout;
        self
    }
    /// `setContentIntent` retains the original PendingIntent's Binder.
    pub fn content_intent(mut self, intent: Option<SpIBinder>) -> Self {
        self.value.content_intent = intent;
        self
    }
    /// `setVisibility` keeps the raw original enum value.
    pub fn visibility(mut self, visibility: i32) -> Self {
        self.value.visibility = visibility;
        self
    }
    /// `setProgress` stores all three Bundle extras, including zero values.
    pub fn progress(mut self, max: i32, index: i32, indeterminate: bool) -> Self {
        self.value.progress_present = true;
        self.value.progress_max_present = true;
        self.value.progress_max = max;
        self.value.progress = index;
        self.value.progress_indeterminate = indeterminate;
        self
    }
    fn apply_build_fields(&mut self) {
        self.value.creation_time_millis = native_system_time::current_time_millis();
        if self.big_text_style {
            self.value.extra_template_present = true;
            self.value.extra_template = Some("android.app.Notification$BigTextStyle".to_utf16_vec());
            // addExtras writes the default null mBigText under the original key.
            self.value.extras_usage_keys |= EXTRAS_USAGE_BIG_TEXT;
        }
    }
}

impl Builder<NoLargeIcon> {
    /// Assign creation time after caller setters, then apply the selected style's extras.
    /// No large Icon means no dimension read; all reached small Icons are resource Icons.
    pub fn build(mut self) -> Notification {
        self.apply_build_fields();
        self.value.reduced_images = Some(true);
        Notification(Arc::new(Mutex::new(self.value)))
    }
}

impl Builder<ResourceLargeIcon> {
    /// The resource large-Icon path performs the original reduceImageSizes dimension read.
    /// The caller supplies the same Context at this build suffix, after creation/style writes.
    pub fn build_with_resource_icon<E>(mut self,
        read_large_icon_limit: impl FnOnce() -> Result<i32, E>) -> Result<Notification, E> {
        self.apply_build_fields();
        // Icon.TYPE_RESOURCE has no Bitmap to resize, but the resource read can fail.
        let _ = read_large_icon_limit()?;
        self.value.reduced_images = Some(true);
        Ok(Notification(Arc::new(Mutex::new(self.value))))
    }
}
