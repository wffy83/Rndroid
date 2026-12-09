// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 NotificationChannel Parcelable body, shared by the original Ranking value owner.
//! This is not an AIDL channel copy: callers parcel the same restored channel fields held by
//! PreferencesHelper, including its non-null sound and AudioAttributes on the current product.

use super::{trimmed_units, NotificationChannel};
use binder::binder_impl::BorrowedParcel;
use binder::{Status, StatusCode};
use crate::native_audio_attributes::AudioAttributes;
use native_binder_death::proxy::{
    read_int as parcel_read_int, read_long as parcel_read_long, read_string16, write_int,
    write_long, write_string16,
};
use crate::native_uri::StringUri;

fn status(code: StatusCode) -> Status {
    Status::from(code)
}
fn read_flag(input: &BorrowedParcel<'_>) -> bool {
    // Parcel.readByte is `(byte)(readInt() & 0xff)`; nonzero is true.
    (parcel_read_int(input) as u8) != 0
}
fn read_bool(input: &BorrowedParcel<'_>) -> bool {
    // Parcel.readBoolean delegates to readInt()!=0 on this Android 14 baseline.
    parcel_read_int(input) != 0
}
fn write_flag(out: &mut BorrowedParcel<'_>, value: bool) -> binder::Result<()> {
    // Parcel.writeByte and writeBoolean both delegate to writeInt on this baseline.
    write_int(out, i32::from(value))
}
fn read_present_text(input: &BorrowedParcel<'_>) -> Option<Vec<u16>> {
    if read_flag(input) {
        trimmed_units(read_string16(input))
    } else {
        None
    }
}
fn write_present_text(out: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> binder::Result<()> {
    write_flag(out, value.is_some())?;
    if let Some(value) = value {
        write_string16(out, Some(value))?;
    }
    Ok(())
}
fn read_long_array(input: &BorrowedParcel<'_>) -> Option<Vec<i64>> {
    let count = parcel_read_int(input);
    // Parcel.createLongArray returns null for negative or overlong lengths rather than
    // allocating/truncating. It does not rewind its cursor for an invalid count.
    let available = input.get_data_size() - input.get_data_position();
    if count < 0 || count > (available >> 3) {
        return None;
    }
    Some((0..count).map(|_| parcel_read_long(input)).collect())
}
fn write_long_array(out: &mut BorrowedParcel<'_>, value: Option<&[i64]>) -> binder::Result<()> {
    let Some(value) = value else { return write_int(out, -1); };
    write_int(
        out,
        i32::try_from(value.len()).map_err(|_| status(StatusCode::BAD_VALUE))?,
    )?;
    for item in value {
        write_long(out, *item)?;
    }
    Ok(())
}

impl NotificationChannel {
    /// `NotificationChannel.writeToParcel`: exact field order, presence ints for Java bytes,
    /// original String16, Uri and AudioAttributes nested owners. No XML field is omitted.
    pub fn write_to_parcel(&self, out: &mut BorrowedParcel<'_>) -> binder::Result<()> {
        write_present_text(out, self.id.as_deref())?;
        write_present_text(out, self.name.as_deref())?;
        write_present_text(out, self.description.as_deref())?;
        write_int(out, self.importance)?;
        write_flag(out, self.bypass_dnd)?;
        write_int(out, self.lockscreen_visibility)?;
        write_flag(out, self.sound.is_some())?;
        if let Some(sound) = &self.sound {
            sound.write_to_parcel(out)?;
        }
        write_flag(out, self.lights)?;
        write_long_array(out, self.vibration.as_deref())?;
        write_int(out, self.user_locked_fields)?;
        write_flag(out, self.user_visible_task_shown)?;
        write_flag(out, self.vibration_enabled)?;
        write_flag(out, self.show_badge)?;
        write_flag(out, self.deleted)?;
        write_present_text(out, self.group.as_deref())?;
        write_int(out, i32::from(self.audio_attributes.is_some()))?;
        if let Some(audio) = &self.audio_attributes {
            audio.write_to_parcel(out)?;
        }
        write_int(out, self.light_color)?;
        write_flag(out, self.blockable_system)?;
        write_int(out, self.allow_bubbles)?;
        write_int(out, self.original_importance)?;
        write_string16(out, self.parent_id.as_deref())?;
        write_string16(out, self.conversation_id.as_deref())?;
        write_flag(out, self.demoted)?;
        write_flag(out, self.important_conversation)?;
        write_long(out, self.deleted_time)?;
        write_flag(out, self.importance_locked_default_app)
    }

    /// `NotificationChannel(Parcel)`. Its constructor trims nullable text to 1000 UTF-16
    /// units and truncates vibration to the original maximum, after reading the full array.
    pub fn read_from_parcel(input: &BorrowedParcel<'_>) -> binder::Result<Self> {
        let id = read_present_text(input);
        let name = read_present_text(input);
        let description = read_present_text(input);
        let importance = parcel_read_int(input);
        let bypass_dnd = read_flag(input);
        let lockscreen_visibility = parcel_read_int(input);
        let sound = if read_flag(input) {
            let sound = StringUri::read_from_parcel(input)?
                .ok_or_else(|| status(StatusCode::UNEXPECTED_NULL))?;
            // The Java Parcel constructor reparses a 1000-unit-trimmed toString, producing a
            // new StringUri even when the parcelled object was another Uri implementation.
            let mut text = sound.as_utf16().to_vec();
            text.truncate(1000);
            Some(StringUri::parse_utf16(text))
        } else {
            None
        };
        let lights = read_flag(input);
        let mut vibration = read_long_array(input);
        if let Some(value) = vibration.as_mut() {
            value.truncate(1000);
        }
        let user_locked_fields = parcel_read_int(input);
        let user_visible_task_shown = read_flag(input);
        let vibration_enabled = read_flag(input);
        let show_badge = read_flag(input);
        let deleted = read_flag(input);
        let group = read_present_text(input);
        let audio_attributes = if parcel_read_int(input) > 0 {
            Some(AudioAttributes::read_from_parcel(input)?)
        } else {
            None
        };
        let light_color = parcel_read_int(input);
        let blockable_system = read_bool(input);
        let allow_bubbles = parcel_read_int(input);
        let original_importance = parcel_read_int(input);
        let parent_id = trimmed_units(read_string16(input));
        let conversation_id = trimmed_units(read_string16(input));
        let demoted = read_bool(input);
        let important_conversation = read_bool(input);
        let deleted_time = parcel_read_long(input);
        let importance_locked_default_app = read_bool(input);
        Ok(Self {
            id,
            name,
            description,
            importance,
            original_importance,
            bypass_dnd,
            lockscreen_visibility,
            sound,
            sound_restored: false,
            lights,
            light_color,
            vibration,
            user_locked_fields,
            user_visible_task_shown,
            vibration_enabled,
            show_badge,
            deleted,
            group,
            audio_attributes,
            blockable_system,
            allow_bubbles,
            importance_locked_default_app,
            parent_id,
            conversation_id,
            demoted,
            important_conversation,
            deleted_time,
        })
    }
}
