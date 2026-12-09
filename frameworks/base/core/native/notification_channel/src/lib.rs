// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/NotificationChannel.java
// Copyright (C) 2016 The Android Open Source Project

//! NotificationChannel value fields and the ordinary (non-backup) policy XML input path.
//! Channel registration, permission, user locking and policy files belong to NMS/PreferencesHelper.

#![allow(missing_docs)]

use crate::native_audio_attributes::AudioAttributes;
use native_notification_value_aidl::aidl::android::app::nativenotification::NativeNotificationChannelValue::NativeNotificationChannelValue;
use crate::native_uri::StringUri;
use crate::native_xml::Element;
use std::slice;
use std::{ffi::c_void, sync::{Arc, Mutex}};
use binder::binder_impl::BorrowedParcel;
use native_context_sdk_abi::StatusRef;
use native_notification_channel_sdk::{ChannelReference, ChannelResult, IdResult, ParcelResult};

pub mod group;
mod parcel;
mod sdk_owner;

/// Retains one genuine object issued by this exact NotificationChannel owner.
/// # Safety
/// The borrowed reference is paired with this Frame producer and remains live
/// until its same allocation is retained; no foreign opaque layout is accepted.
pub unsafe fn retain_sdk_reference(reference: &ChannelReference) -> Arc<Mutex<NotificationChannel>> {
    Arc::increment_strong_count(reference.data.cast::<Mutex<NotificationChannel>>());
    Arc::from_raw(reference.data.cast())
}

/// Wraps the exact PreferencesHelper/NotificationRecord reference without copying its fields
/// or substituting another lock. Only the original Framework producer reads the object.
pub fn as_sdk(channel: Arc<Mutex<NotificationChannel>>) -> native_notification_channel_sdk::NotificationChannel {
    unsafe { native_notification_channel_sdk::NotificationChannel::from_owned_reference(sdk_reference(channel)) }
}

fn sdk_reference(channel: Arc<Mutex<NotificationChannel>>) -> ChannelReference {
    ChannelReference {
        data: Arc::into_raw(channel).cast(), retain: sdk_retain, release: sdk_release,
        id: sdk_id, audio_attributes: sdk_audio_attributes, importance: sdk_importance,
        user_locked_fields: sdk_user_locked_fields, write_to_parcel: sdk_write_to_parcel,
    }
}

/// This Channel class's original CREATOR operation on its same-version Native Parcel value.
/// Success transfers one Framework-owned Channel; failure preserves the original Status lease.
/// # Safety
/// A nonnull Parcel and the synchronous result/output backing remain live through this call.
/// A null Parcel follows the original null-input failure instead of creating a Channel.
// API: F:android.app.NotificationChannel#CREATOR, M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
#[no_mangle]
pub unsafe extern "C" fn native_notification_channel_sdk_from_parcel(parcel: *mut c_void,
    receive: ChannelResult, output: *mut c_void) {
    let result = BorrowedParcel::from_raw(parcel.cast())
        .ok_or_else(|| native_binder_failure_sdk::callback_failure_to_status(
            native_context_sdk::null_pointer_failure()))
        .and_then(|parcel| {
            let mut value: NativeNotificationChannelValue = parcel.read()?;
            // NotificationChannel(Parcel) trims these fields on input, including fields
            // whose setters preserve a longer value. The Native typed encoding must retain
            // that constructor behavior and the null/empty distinction.
            for text in [&mut value.id, &mut value.name, &mut value.description,
                &mut value.soundUri, &mut value.group, &mut value.parentId,
                &mut value.conversationId] {
                if let Some(text) = text.as_mut() { text.truncate(1000); }
            }
            if let Some(vibration) = value.vibration.as_mut() { vibration.truncate(1000); }
            // This transient field is absent from the original Parcel body.
            value.soundRestored = false;
            NotificationChannel::from_wire(&value).map_err(|ChannelValueError::Audio(error)| error)
        });
    match result {
        Ok(value) => {
            let reference = sdk_reference(Arc::new(Mutex::new(value)));
            // Success transfers the one retained reference; the receiving SDK adopts it.
            receive(output, &reference, StatusRef::OK);
        }
        Err(error) => receive(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}

// API: F:android.app.NotificationChannel#CREATOR
unsafe extern "C" fn sdk_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<NotificationChannel>>());
}
// API: F:android.app.NotificationChannel#CREATOR
unsafe extern "C" fn sdk_release(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<Mutex<NotificationChannel>>());
}
// API: M:android.app.NotificationChannel#getId()
unsafe extern "C" fn sdk_id(data: *const c_void, receive: IdResult, output: *mut c_void) {
    let channel = (*data.cast::<Mutex<NotificationChannel>>()).lock()
        .unwrap_or_else(|error| error.into_inner());
    let id = channel.id.as_deref();
    receive(output, id.is_some(), id.map_or(std::ptr::null(), <[u16]>::as_ptr), id.map_or(0, <[u16]>::len));
}
// API: M:android.app.NotificationChannel#getAudioAttributes()
unsafe extern "C" fn sdk_audio_attributes(data: *const c_void) -> native_audio_attributes_sdk::AudioAttributesReference {
    let channel = (*data.cast::<Mutex<NotificationChannel>>()).lock()
        .unwrap_or_else(|error| error.into_inner());
    channel.audio_attributes.as_ref().map_or(native_audio_attributes_sdk::AudioAttributesReference::ABSENT,
        AudioAttributes::owned_sdk_reference)
}
// API: M:android.app.NotificationChannel#getImportance()
unsafe extern "C" fn sdk_importance(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<NotificationChannel>>()).lock().unwrap_or_else(|error| error.into_inner()).importance
}
// API: M:android.app.NotificationChannel#getUserLockedFields()
unsafe extern "C" fn sdk_user_locked_fields(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<NotificationChannel>>()).lock().unwrap_or_else(|error| error.into_inner()).user_locked_fields
}
// API: M:android.app.NotificationChannel#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn sdk_write_to_parcel(data: *const c_void, parcel: *mut c_void, _flags: i32,
    receive: ParcelResult, output: *mut c_void) {
    let result = BorrowedParcel::from_raw(parcel.cast())
        .ok_or_else(|| native_binder_failure_sdk::callback_failure_to_status(
            native_context_sdk::null_pointer_failure()))
        .and_then(|mut parcel| {
            let channel = (*data.cast::<Mutex<NotificationChannel>>()).lock()
                .unwrap_or_else(|error| error.into_inner());
            parcel.write(&channel.to_wire()).map_err(binder::Status::from)
        });
    match result {
        Ok(()) => receive(output, StatusRef::OK),
        Err(error) => receive(output, StatusRef::borrow(&error)),
    }
}

/// Text fields retain UTF-16 code units so Android's 1000-unit truncation does not replace a
/// split surrogate with U+FFFD. This is value data, not a Java String compatibility runtime.
pub type ChannelText = Vec<u16>;

/// One nullable UTF-16 field borrowed only for a synchronous local NMS call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BorrowedChannelText {
    present: bool,
    data: *const u16,
    length: usize,
}
impl BorrowedChannelText {
    fn new(value: Option<&[u16]>) -> Self {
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
    unsafe fn owned(self) -> Option<Vec<u16>> {
        self.present
            .then(|| slice::from_raw_parts(self.data, self.length).to_vec())
    }
}

/// One nullable long array borrowed only for a synchronous local NMS call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BorrowedChannelLongs {
    present: bool,
    data: *const i64,
    length: usize,
}
impl BorrowedChannelLongs {
    fn new(value: Option<&[i64]>) -> Self {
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
    unsafe fn owned(self) -> Option<Vec<i64>> {
        self.present
            .then(|| slice::from_raw_parts(self.data, self.length).to_vec())
    }
}

/// C-layout borrowed projection of one original NotificationChannel. The Framework client
/// prepares these from its live channel list, and the NMS image reads them synchronously; the
/// process-shared NotificationManager class DSO never interprets a Rust value layout.
#[repr(C)]
pub struct LocalChannelView {
    origin: *mut std::ffi::c_void,
    replace: unsafe extern "C" fn(*mut std::ffi::c_void, *const LocalChannelView) -> bool,
    id: BorrowedChannelText,
    name: BorrowedChannelText,
    description: BorrowedChannelText,
    importance: i32,
    original_importance: i32,
    bypass_dnd: bool,
    lockscreen_visibility: i32,
    sound: BorrowedChannelText,
    sound_restored: bool,
    lights: bool,
    light_color: i32,
    vibration: BorrowedChannelLongs,
    user_locked_fields: i32,
    user_visible_task_shown: bool,
    vibration_enabled: bool,
    show_badge: bool,
    deleted: bool,
    group: BorrowedChannelText,
    audio_present: bool,
    audio_usage: i32,
    audio_content_type: i32,
    audio_source: i32,
    audio_flags: i32,
    blockable_system: bool,
    allow_bubbles: i32,
    importance_locked_default_app: bool,
    parent_id: BorrowedChannelText,
    conversation_id: BorrowedChannelText,
    demoted: bool,
    important_conversation: bool,
    deleted_time: i64,
}
impl LocalChannelView {
    unsafe extern "C" fn replace_original(
        origin: *mut std::ffi::c_void,
        replacement: *const LocalChannelView,
    ) -> bool {
        match (*replacement).owned() {
            Ok(value) => {
                *origin.cast::<NotificationChannel>() = value;
                true
            }
            Err(_) => false,
        }
    }

    /// Borrow the original mutable channel object; NMS invokes `write_back` even when a later
    /// channel fails, retaining mutations already made by PreferencesHelper in a local call.
    pub fn borrow_mut(value: &mut NotificationChannel) -> Self {
        let mut view = Self::borrow(value);
        view.origin = (value as *mut NotificationChannel).cast();
        view
    }

    /// Reflect one local NMS mutation through an operation owned by the channel's originating
    /// image. The shared NotificationManager DSO does not inspect the Rust channel layout.
    /// # Safety
    /// The originating mutable channel and `replacement` view remain live through this call.
    pub unsafe fn write_back(&self, replacement: &LocalChannelView) -> bool {
        !self.origin.is_null() && (self.replace)(self.origin, replacement)
    }

    /// Convert a borrowed local call value without normalizing its nullable fields.
    pub fn borrow(value: &NotificationChannel) -> Self {
        let (audio_present, audio_usage, audio_content_type, audio_source, audio_flags) = value
            .audio_attributes
            .as_ref()
            .map_or((false, 0, 0, 0, 0), |audio| {
                (
                    true,
                    audio.usage(),
                    audio.content_type(),
                    audio.source(),
                    audio.raw_flags(),
                )
            });
        Self {
            origin: std::ptr::null_mut(),
            replace: Self::replace_original,
            id: BorrowedChannelText::new(value.id.as_deref()),
            name: BorrowedChannelText::new(value.name.as_deref()),
            description: BorrowedChannelText::new(value.description.as_deref()),
            importance: value.importance,
            original_importance: value.original_importance,
            bypass_dnd: value.bypass_dnd,
            lockscreen_visibility: value.lockscreen_visibility,
            sound: BorrowedChannelText::new(value.sound.as_ref().map(StringUri::as_utf16)),
            sound_restored: value.sound_restored,
            lights: value.lights,
            light_color: value.light_color,
            vibration: BorrowedChannelLongs::new(value.vibration.as_deref()),
            user_locked_fields: value.user_locked_fields,
            user_visible_task_shown: value.user_visible_task_shown,
            vibration_enabled: value.vibration_enabled,
            show_badge: value.show_badge,
            deleted: value.deleted,
            group: BorrowedChannelText::new(value.group.as_deref()),
            audio_present,
            audio_usage,
            audio_content_type,
            audio_source,
            audio_flags,
            blockable_system: value.blockable_system,
            allow_bubbles: value.allow_bubbles,
            importance_locked_default_app: value.importance_locked_default_app,
            parent_id: BorrowedChannelText::new(value.parent_id.as_deref()),
            conversation_id: BorrowedChannelText::new(value.conversation_id.as_deref()),
            demoted: value.demoted,
            important_conversation: value.important_conversation,
            deleted_time: value.deleted_time,
        }
    }
    /// Read one borrowed view while its originating caller remains in the local call. A
    /// malformed AudioAttributes value is reported, not silently replaced by defaults.
    /// # Safety
    /// Every present field points into the live caller's NotificationChannel until return.
    pub unsafe fn owned(&self) -> binder::Result<NotificationChannel> {
        Ok(NotificationChannel {
            id: self.id.owned(),
            name: self.name.owned(),
            description: self.description.owned(),
            importance: self.importance,
            original_importance: self.original_importance,
            bypass_dnd: self.bypass_dnd,
            lockscreen_visibility: self.lockscreen_visibility,
            sound: self.sound.owned().map(StringUri::parse_utf16),
            sound_restored: self.sound_restored,
            lights: self.lights,
            light_color: self.light_color,
            vibration: self.vibration.owned(),
            user_locked_fields: self.user_locked_fields,
            user_visible_task_shown: self.user_visible_task_shown,
            vibration_enabled: self.vibration_enabled,
            show_badge: self.show_badge,
            deleted: self.deleted,
            group: self.group.owned(),
            audio_attributes: if self.audio_present {
                Some(
                    AudioAttributes::from_raw_reached(
                        self.audio_usage,
                        self.audio_content_type,
                        self.audio_source,
                        self.audio_flags,
                    )?,
                )
            } else {
                None
            },
            blockable_system: self.blockable_system,
            allow_bubbles: self.allow_bubbles,
            importance_locked_default_app: self.importance_locked_default_app,
            parent_id: self.parent_id.owned(),
            conversation_id: self.conversation_id.owned(),
            demoted: self.demoted,
            important_conversation: self.important_conversation,
            deleted_time: self.deleted_time,
        })
    }
}

fn trimmed(value: Option<&str>) -> Option<ChannelText> {
    value.map(|value| value.encode_utf16().take(1000).collect())
}

fn trimmed_units(value: Option<ChannelText>) -> Option<ChannelText> {
    value.map(|mut value| {
        value.truncate(1000);
        value
    })
}

#[derive(Clone, Debug)]
pub struct NotificationChannel {
    pub id: Option<ChannelText>,
    pub name: Option<ChannelText>,
    pub description: Option<ChannelText>,
    pub importance: i32,
    pub original_importance: i32,
    pub bypass_dnd: bool,
    pub lockscreen_visibility: i32,
    pub sound: Option<StringUri>,
    pub sound_restored: bool,
    pub lights: bool,
    pub light_color: i32,
    pub vibration: Option<Vec<i64>>,
    pub user_locked_fields: i32,
    pub user_visible_task_shown: bool,
    pub vibration_enabled: bool,
    pub show_badge: bool,
    pub deleted: bool,
    pub group: Option<ChannelText>,
    pub audio_attributes: Option<AudioAttributes>,
    pub blockable_system: bool,
    pub allow_bubbles: i32,
    pub importance_locked_default_app: bool,
    pub parent_id: Option<ChannelText>,
    pub conversation_id: Option<ChannelText>,
    pub demoted: bool,
    pub important_conversation: bool,
    pub deleted_time: i64,
}

/// A nested AudioAttributes value outside the reached ordinary Builder projection cannot be
/// silently converted into a default NotificationChannel during typed Binder transport.
#[derive(Debug)]
pub enum ChannelValueError {
    /// Original AudioAttributes value construction is not paired for this capture source.
    Audio(binder::Status),
}
impl std::fmt::Display for ChannelValueError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Audio(error) => write!(out, "NotificationChannel audio: {error}"),
        }
    }
}
impl std::error::Error for ChannelValueError {}

impl NotificationChannel {
    /// Snapshot the live Channel only at the original typed Binder serialization point.
    /// Ranking retains the same `Arc<Mutex<NotificationChannel>>` until this call; this method
    /// does not create a second PreferencesHelper channel object or run Builder setters.
    pub fn to_wire(&self) -> NativeNotificationChannelValue {
        let (audio_present, audio_usage, audio_content, audio_source, audio_raw_flags) = self
            .audio_attributes
            .as_ref()
            .map_or((false, 0, 0, 0, 0), |audio| {
                (
                    true,
                    audio.usage(),
                    audio.content_type(),
                    audio.source(),
                    audio.raw_flags(),
                )
            });
        NativeNotificationChannelValue {
            r#id: self.id.clone(),
            r#name: self.name.clone(),
            r#description: self.description.clone(),
            r#importance: self.importance,
            r#originalImportance: self.original_importance,
            r#bypassDnd: self.bypass_dnd,
            r#lockscreenVisibility: self.lockscreen_visibility,
            r#soundUri: self.sound.as_ref().map(|value| value.as_utf16().to_vec()),
            r#soundRestored: self.sound_restored,
            r#lights: self.lights,
            r#lightColor: self.light_color,
            r#vibration: self.vibration.clone(),
            r#userLockedFields: self.user_locked_fields,
            r#userVisibleTaskShown: self.user_visible_task_shown,
            r#vibrationEnabled: self.vibration_enabled,
            r#showBadge: self.show_badge,
            r#deleted: self.deleted,
            r#group: self.group.clone(),
            r#hasAudioAttributes: audio_present,
            r#audioUsage: audio_usage,
            r#audioContentType: audio_content,
            r#audioSource: audio_source,
            r#audioRawFlags: audio_raw_flags,
            r#blockableSystem: self.blockable_system,
            r#allowBubbles: self.allow_bubbles,
            r#importanceLockedDefaultApp: self.importance_locked_default_app,
            r#parentId: self.parent_id.clone(),
            r#conversationId: self.conversation_id.clone(),
            r#demoted: self.demoted,
            r#importantConversation: self.important_conversation,
            r#deletedTime: self.deleted_time,
        }
    }

    /// Recreate a Channel value from the owner-specific typed Binder payload. Nullable arrays
    /// and UTF-16 units are copied exactly; the original constructor's 1000-unit trimming is
    /// not rerun during unparcelling. The ordinary AudioAttributes projection retains raw flags.
    pub fn from_wire(value: &NativeNotificationChannelValue) -> Result<Self, ChannelValueError> {
        let audio_attributes = if value.hasAudioAttributes {
            Some(
                AudioAttributes::from_raw_reached(
                    value.audioUsage,
                    value.audioContentType,
                    value.audioSource,
                    value.audioRawFlags,
                )
                .map_err(ChannelValueError::Audio)?,
            )
        } else {
            None
        };
        Ok(Self {
            id: value.id.clone(),
            name: value.name.clone(),
            description: value.description.clone(),
            importance: value.importance,
            original_importance: value.originalImportance,
            bypass_dnd: value.bypassDnd,
            lockscreen_visibility: value.lockscreenVisibility,
            sound: value.soundUri.clone().map(StringUri::parse_utf16),
            sound_restored: value.soundRestored,
            lights: value.lights,
            light_color: value.lightColor,
            vibration: value.vibration.clone(),
            user_locked_fields: value.userLockedFields,
            user_visible_task_shown: value.userVisibleTaskShown,
            vibration_enabled: value.vibrationEnabled,
            show_badge: value.showBadge,
            deleted: value.deleted,
            group: value.group.clone(),
            audio_attributes,
            blockable_system: value.blockableSystem,
            allow_bubbles: value.allowBubbles,
            importance_locked_default_app: value.importanceLockedDefaultApp,
            parent_id: value.parentId.clone(),
            conversation_id: value.conversationId.clone(),
            demoted: value.demoted,
            important_conversation: value.importantConversation,
            deleted_time: value.deletedTime,
        })
    }
    /// Constructor deliberately does not validate id/name/importance; PreferencesHelper owns
    /// registration validation. Name and id use the original UTF-16 truncation.
    pub fn new(id: Option<&str>, name: Option<&str>, importance: i32) -> Self {
        Self::from_utf16(trimmed(id), trimmed(name), importance)
    }

    /// The same constructor for String units obtained from the original policy parser.
    pub fn from_utf16(id: Option<ChannelText>, name: Option<ChannelText>, importance: i32) -> Self {
        Self {
            id: trimmed_units(id),
            name: trimmed_units(name),
            description: None,
            importance,
            original_importance: -1000,
            bypass_dnd: false,
            lockscreen_visibility: -1000,
            sound: Some(StringUri::parse(
                "content://settings/system/notification_sound",
            )),
            sound_restored: false,
            lights: false,
            light_color: 0,
            vibration: None,
            user_locked_fields: 0,
            user_visible_task_shown: false,
            vibration_enabled: false,
            show_badge: true,
            deleted: false,
            group: None,
            audio_attributes: Some(AudioAttributes::notification_default()),
            blockable_system: false,
            allow_bubbles: -1,
            importance_locked_default_app: false,
            parent_id: None,
            conversation_id: None,
            demoted: false,
            important_conversation: false,
            deleted_time: -1,
        }
    }

    pub fn set_name(&mut self, name: Option<&str>) {
        self.name = trimmed(name);
    }
    /// Original setSound stores the supplied same Uri and AudioAttributes values.
    pub fn set_sound(&mut self, sound: Option<StringUri>, attributes: Option<AudioAttributes>) {
        self.sound = sound;
        self.audio_attributes = attributes;
    }
    /// Original setBlockable for a system notification channel.
    pub fn set_blockable(&mut self, blockable: bool) { self.blockable_system = blockable; }
    pub fn set_name_utf16(&mut self, name: Option<ChannelText>) {
        self.name = trimmed_units(name);
    }
    pub fn set_description(&mut self, description: Option<&str>) {
        self.description = trimmed(description);
    }
    pub fn set_description_utf16(&mut self, description: Option<ChannelText>) {
        self.description = trimmed_units(description);
    }

    pub fn set_vibration_pattern(&mut self, pattern: Option<Vec<i64>>) {
        self.vibration_enabled = pattern
            .as_ref()
            .map(|value| !value.is_empty())
            .unwrap_or(false);
        self.vibration = pattern;
    }

    /// NotificationChannel.populateFromXml, forRestore=false. Constructor-owned id/name and
    /// importance are not read here. Setters execute in original order, including partial
    /// updates before an invalid AudioAttributes Builder input throws.
    pub fn populate_from_xml(&mut self, element: &Element) -> Result<(), String> {
        self.description = trimmed_units(element.utf16("desc"));
        self.bypass_dnd = integer(element, "priority", 0) != 0;
        self.lockscreen_visibility = integer(element, "visibility", -1000);
        let sound = element.utf16("sound").map(StringUri::parse_utf16);
        let audio = AudioAttributes::from_usage_content_flags(
            integer(element, "usage", 5),
            integer(element, "content_type", 4),
            integer(element, "flags", 0),
        )?;
        self.sound = sound;
        self.audio_attributes = Some(audio);
        self.lights = element.boolean("lights", false);
        self.light_color = integer(element, "light_color", 0);
        let vibration = element
            .utf16("vibration")
            .filter(|value| !value.is_empty())
            .map(|value| {
                // String.split(",") drops trailing empty entries; each malformed long becomes 0.
                let values: Vec<_> = value.split(|unit| *unit == u16::from(b',')).collect();
                let end = values
                    .iter()
                    .rposition(|part| !part.is_empty())
                    .map(|i| i + 1)
                    .unwrap_or(0);
                values[..end]
                    .iter()
                    .map(|part| {
                        String::from_utf16(part)
                            .ok()
                            .and_then(|value| value.parse::<i64>().ok())
                            .unwrap_or(0)
                    })
                    .collect()
            });
        self.set_vibration_pattern(vibration);
        self.vibration_enabled = element.boolean("vibration_enabled", false);
        self.show_badge = element.boolean("show_badge", false);
        self.deleted = element.boolean("deleted", false);
        self.deleted_time = long(element, "del_time", -1);
        self.group = element.utf16("group");
        self.user_locked_fields |= integer(element, "locked", 0);
        self.user_visible_task_shown = element.boolean("fgservice", false);
        self.blockable_system = element.boolean("blockable_system", false);
        self.allow_bubbles = integer(element, "allow_bubbles", -1);
        self.original_importance = integer(element, "orig_imp", -1000);
        self.parent_id = element.utf16("parent");
        self.conversation_id = element.utf16("conv_id");
        self.demoted = element.boolean("dem", false);
        self.important_conversation = element.boolean("imp_conv", false);
        Ok(())
    }

    /// Original non-backup XML field order through the existing ABX typed serializer. Backup
    /// URI canonicalization and the policy file transaction remain outside this value method.
    pub fn write_policy_xml(
        &self,
        out: &mut crate::native_xml::serializer::ResolvedSerializer<'_>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        out.start_tag("channel")?;
        let id = self.id.as_ref().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "NotificationChannel id is null",
            )
        })?;
        out.attribute_utf16("id", id)?;
        if let Some(value) = &self.name {
            out.attribute_utf16("name", value)?;
        }
        if let Some(value) = &self.description {
            out.attribute_utf16("desc", value)?;
        }
        if self.importance != -1000 {
            out.attribute_int("importance", self.importance)?;
        }
        if self.bypass_dnd {
            out.attribute_int("priority", 2)?;
        }
        if self.lockscreen_visibility != -1000 {
            out.attribute_int("visibility", self.lockscreen_visibility)?;
        }
        if let Some(sound) = &self.sound {
            out.attribute_utf16("sound", sound.as_utf16())?;
        }
        if let Some(audio) = &self.audio_attributes {
            out.attribute_int("usage", audio.usage())?;
            out.attribute_int("content_type", audio.content_type())?;
            out.attribute_int("flags", audio.flags())?;
        }
        if self.lights {
            out.attribute_boolean("lights", true)?;
        }
        if self.light_color != 0 {
            out.attribute_int("light_color", self.light_color)?;
        }
        if self.vibration_enabled {
            out.attribute_boolean("vibration_enabled", true)?;
        }
        if let Some(pattern) = &self.vibration {
            let value = pattern
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            out.attribute("vibration", &value)?;
        }
        if self.user_locked_fields != 0 {
            out.attribute_int("locked", self.user_locked_fields)?;
        }
        if self.user_visible_task_shown {
            out.attribute_boolean("fgservice", true)?;
        }
        if self.show_badge {
            out.attribute_boolean("show_badge", true)?;
        }
        if self.deleted {
            out.attribute_boolean("deleted", true)?;
        }
        if self.deleted_time >= 0 {
            out.attribute_long("del_time", self.deleted_time)?;
        }
        if let Some(group) = &self.group {
            out.attribute_utf16("group", group)?;
        }
        if self.blockable_system {
            out.attribute_boolean("blockable_system", true)?;
        }
        if self.allow_bubbles != -1 {
            out.attribute_int("allow_bubbles", self.allow_bubbles)?;
        }
        if self.original_importance != -1000 {
            out.attribute_int("orig_imp", self.original_importance)?;
        }
        if let Some(parent) = &self.parent_id {
            out.attribute_utf16("parent", parent)?;
        }
        if let Some(conversation) = &self.conversation_id {
            out.attribute_utf16("conv_id", conversation)?;
        }
        if self.demoted {
            out.attribute_boolean("dem", true)?;
        }
        if self.important_conversation {
            out.attribute_boolean("imp_conv", true)?;
        }
        // importance_locked_default_app has another authority; sound_restored is transient.
        out.end_tag("channel")
    }
}

impl PartialEq for NotificationChannel {
    fn eq(&self, other: &Self) -> bool {
        // NotificationChannel.equals excludes the transient sound-restored field.
        self.id == other.id
            && self.name == other.name
            && self.description == other.description
            && self.importance == other.importance
            && self.original_importance == other.original_importance
            && self.bypass_dnd == other.bypass_dnd
            && self.lockscreen_visibility == other.lockscreen_visibility
            && self.sound == other.sound
            && self.lights == other.lights
            && self.light_color == other.light_color
            && self.vibration == other.vibration
            && self.user_locked_fields == other.user_locked_fields
            && self.user_visible_task_shown == other.user_visible_task_shown
            && self.vibration_enabled == other.vibration_enabled
            && self.show_badge == other.show_badge
            && self.deleted == other.deleted
            && self.group == other.group
            && self.audio_attributes == other.audio_attributes
            && self.blockable_system == other.blockable_system
            && self.allow_bubbles == other.allow_bubbles
            && self.importance_locked_default_app == other.importance_locked_default_app
            && self.parent_id == other.parent_id
            && self.conversation_id == other.conversation_id
            && self.demoted == other.demoted
            && self.important_conversation == other.important_conversation
            && self.deleted_time == other.deleted_time
    }
}
impl Eq for NotificationChannel {}

fn integer(element: &Element, name: &str, default: i32) -> i32 {
    element
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i32())
        .unwrap_or(default)
}

fn long(element: &Element, name: &str, default: i64) -> i64 {
    element
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i64())
        .unwrap_or(default)
}
