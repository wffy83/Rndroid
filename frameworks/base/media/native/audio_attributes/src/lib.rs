// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/media/java/android/media/AudioAttributes.java
// Copyright (C) 2014 The Android Open Source Project

//! AudioAttributes' ordinary Builder value path used by notification channels. No audio
//! policy, playback, capture or process-global state is duplicated here.

use binder::binder_impl::BorrowedParcel;
use native_audio_attributes_sdk::AudioAttributesReference;
use std::{ffi::c_void, sync::Arc};
use binder::{Status, StatusCode};
use native_binder_death::proxy::{read_int, write_int};
mod builder_sdk_owner;

/// AudioAttributes.SDK_USAGES in original array order. The system-only call-assistant usage
/// has a suppression entry below but is not part of the public SDK iteration.
pub fn sdk_usages() -> &'static [i32] {
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16]
}

/// AudioAttributes.SUPPRESSIBLE_USAGES.get(usage), including SparseIntArray's default zero.
/// This is the original class-static mapping consulted for each Zen restriction call.
pub fn suppressible_usage(usage: i32) -> i32 {
    match usage {
        5 | 8 | 9 | 10 => 1,                 // SUPPRESSIBLE_NOTIFICATION
        6 | 7 => 2,                          // SUPPRESSIBLE_CALL
        2 | 3 | 11 | 17 => 3,                 // SUPPRESSIBLE_NEVER
        4 => 4,                              // SUPPRESSIBLE_ALARM
        0 | 1 | 12 | 14 | 16 => 5,            // SUPPRESSIBLE_MEDIA
        13 => 6,                             // SUPPRESSIBLE_SYSTEM
        _ => 0,
    }
}

/// Original usageToString switch. This does not normalize through Builder.setUsage:
/// legacy notification usages keep their names, and virtual/unknown values use the fallback.
pub fn usage_to_string(usage: i32) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    Cow::Borrowed(match usage {
        0 => "USAGE_UNKNOWN",
        1 => "USAGE_MEDIA",
        2 => "USAGE_VOICE_COMMUNICATION",
        3 => "USAGE_VOICE_COMMUNICATION_SIGNALLING",
        4 => "USAGE_ALARM",
        5 => "USAGE_NOTIFICATION",
        6 => "USAGE_NOTIFICATION_RINGTONE",
        7 => "USAGE_NOTIFICATION_COMMUNICATION_REQUEST",
        8 => "USAGE_NOTIFICATION_COMMUNICATION_INSTANT",
        9 => "USAGE_NOTIFICATION_COMMUNICATION_DELAYED",
        10 => "USAGE_NOTIFICATION_EVENT",
        11 => "USAGE_ASSISTANCE_ACCESSIBILITY",
        12 => "USAGE_ASSISTANCE_NAVIGATION_GUIDANCE",
        13 => "USAGE_ASSISTANCE_SONIFICATION",
        14 => "USAGE_GAME",
        16 => "USAGE_ASSISTANT",
        17 => "USAGE_CALL_ASSISTANT",
        1000 => "USAGE_EMERGENCY",
        1001 => "USAGE_SAFETY",
        1002 => "USAGE_VEHICLE_STATUS",
        1003 => "USAGE_ANNOUNCEMENT",
        _ => return Cow::Owned(format!("unknown usage {usage}")),
    })
}

/// Immutable result of the ordinary usage/content/flags Builder path. Other Builder inputs
/// (system usage, capture, tags and Bundle) are not yet exposed by this Native surface.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioAttributes(Arc<AudioAttributesFields>);

#[derive(Debug, Eq, PartialEq)]
struct AudioAttributesFields {
    usage: i32,
    content_type: i32,
    // These ordinary Builder values retain the original invalid capture source. The current
    // owner has no setCapturePreset, addTag or addBundle producer; their Parcel branches cannot
    // be silently replaced with another value when received from a different producer.
    source: i32,
    flags: i32,
}

impl AudioAttributes {
    /// Borrows this same original immutable object for a synchronous API view.
    pub fn as_sdk_reference(&self) -> AudioAttributesReference {
        AudioAttributesReference { data: Arc::as_ptr(&self.0).cast(),
            retain: Some(retain_audio), release: Some(release_audio) }
    }
    /// Acquires one original object reference for an API getter result.
    pub fn owned_sdk_reference(&self) -> AudioAttributesReference {
        let reference = self.as_sdk_reference();
        unsafe { retain_audio(reference.data) };
        reference
    }
    /// Adopts this producer's own previously issued reference inside the Framework owner.
    /// # Safety
    /// The owned reference was issued by this canonical AudioAttributes producer, not another
    /// descriptor provider. The call consumes that reference exactly once.
    pub unsafe fn from_owned_reference(reference: AudioAttributesReference) -> Self {
        Self(unsafe { Arc::from_raw(reference.data.cast::<AudioAttributesFields>()) })
    }
    /// Retains this producer's own object during an original Notification borrowed view.
    /// # Safety
    /// The descriptor belongs to this canonical owner and is protected through this call.
    pub unsafe fn from_borrowed_reference(reference: AudioAttributesReference) -> Self {
        unsafe { retain_audio(reference.data); Self::from_owned_reference(reference) }
    }
    /// Executes setUsage, setContentType, setFlags and build, in that order.
    pub fn from_usage_content_flags(
        usage: i32,
        content_type: i32,
        flags: i32,
    ) -> Result<Self, String> {
        if !(0..=16).contains(&usage) {
            return Err(format!("Invalid usage {usage}"));
        }
        if !(0..=4).contains(&content_type) {
            return Err(format!("Invalid content type {content_type}"));
        }
        Ok(Self(Arc::new(AudioAttributesFields {
            usage: if (7..=9).contains(&usage) { 5 } else { usage },
            content_type,
            source: -1,
            // Builder.setFlags accepts public plus BYPASS flags. build adds the default
            // mute-haptics flag; getFlags must not expose either BYPASS or mute-haptics.
            flags: (flags & 0x1d1) | 0x800,
        })))
    }

    /// Notification.AUDIO_ATTRIBUTES_DEFAULT: notification / sonification.
    pub fn notification_default() -> Self {
        let reference = native_audio_attributes_sdk::AudioAttributes::notification_default().into_reference();
        // This canonical reference was issued by this owner through Notification's field.
        unsafe { Self::from_owned_reference(reference) }
    }

    /// Telecom's setUsage(USAGE_NOTIFICATION)-only Builder retains unknown content type.
    pub fn notification_usage_only() -> Self {
        Self(Arc::new(AudioAttributesFields {
            usage: 5,
            content_type: 0,
            source: -1,
            flags: 0x800,
        }))
    }

    /// AudioAttributes.getUsage for ordinary SDK usages.
    pub fn usage(&self) -> i32 {
        self.0.usage
    }
    /// AudioAttributes.getContentType.
    pub fn content_type(&self) -> i32 {
        self.0.content_type
    }
    /// The retained capture source; the reached Notification Builder leaves it invalid (-1).
    pub fn source(&self) -> i32 {
        self.0.source
    }
    /// AudioAttributes.getFlags exposes FLAG_ALL_PUBLIC, not all stored flags.
    pub fn flags(&self) -> i32 {
        self.0.flags & 0x111
    }
    /// The stored `mFlags`, including the default Builder mute-haptics bit. Typed Channel
    /// transport must use this rather than `getFlags()`, which masks that bit before returning.
    pub fn raw_flags(&self) -> i32 {
        self.0.flags
    }
    /// Reconstructs the original reached Parcel/typed-value projection without running Builder
    /// setters again. A second Builder pass would mask raw flags and add default bits at the
    /// wrong time. Capture presets other than the reached invalid source still need their own
    /// owner producer and cannot be silently normalized to the default Notification attributes.
    pub fn from_raw_reached(
        usage: i32,
        content_type: i32,
        source: i32,
        raw_flags: i32,
    ) -> binder::Result<Self> {
        if source != -1 {
            return Err(Status::from(StatusCode::INVALID_OPERATION));
        }
        Ok(Self(Arc::new(AudioAttributesFields {
            usage,
            content_type,
            source,
            flags: raw_flags,
        })))
    }
    /// Original default Builder haptic policy.
    pub fn are_haptic_channels_muted(&self) -> bool {
        self.0.flags & 0x800 != 0
    }

    /// AudioAttributes.writeToParcel(flags=0) for the original ordinary Builder values:
    /// usage/content/source/raw flags, parcel flags, empty String[] tags and null Bundle.
    /// `getFlags()` is deliberately not used: it masks the retained mute-haptic bit.
    pub fn write_to_parcel(&self, out: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        write_int(out, self.0.usage)?;
        write_int(out, self.0.content_type)?;
        write_int(out, self.0.source)?;
        write_int(out, self.0.flags)?;
        write_int(out, 0)?; // writeToParcel flags: tags are not flattened.
        write_int(out, 0)?; // The Builder's HashSet<String> is empty on this reached path.
        write_int(out, -1977) // ATTR_PARCEL_IS_NULL_BUNDLE.
    }

    /// AudioAttributes(Parcel) for the same reached Builder projection. Other capture presets,
    /// tags and Bundle payloads remain explicit unsupported input, not default attributes.
    pub fn read_from_parcel(input: &BorrowedParcel<'_>) -> binder::Result<Self> {
        let usage = read_int(input);
        let content_type = read_int(input);
        let source = read_int(input);
        let flags = read_int(input);
        let parcel_flags = read_int(input);
        let tag_count = read_int(input);
        if source != -1 || parcel_flags != 0 || tag_count != 0 {
            return Err(Status::from(StatusCode::INVALID_OPERATION));
        }
        let bundle_marker = read_int(input);
        if bundle_marker != -1977 {
            return Err(Status::from(StatusCode::INVALID_OPERATION));
        }
        Ok(Self(Arc::new(AudioAttributesFields {
            usage,
            content_type,
            source,
            flags,
        })))
    }
}

// API: M:android.app.NotificationChannel#getAudioAttributes()
unsafe extern "C" fn retain_audio(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<AudioAttributesFields>()) };
}
// API: M:android.app.NotificationChannel#getAudioAttributes()
unsafe extern "C" fn release_audio(data: *const c_void) {
    unsafe { Arc::decrement_strong_count(data.cast::<AudioAttributesFields>()) };
}
