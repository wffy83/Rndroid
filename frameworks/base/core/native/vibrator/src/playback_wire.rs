// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 CombinedVibration for the original IVibratorManagerService wire.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::{callback_failure_to_status, status_to_callback_failure};
use native_handler_runtime::CallbackFailure;
use crate::native_vibration_effect::{combined::{CombinedVibration, Kind}, Segment, VibrationEffect};

pub(super) fn write_combined(parcel: &mut BorrowedParcel<'_>, effect: &CombinedVibration)
    -> binder::Result<()> {
    match effect.kind() {
        Kind::Mono(effect) => {
            proxy::write_int(parcel, 1)?;
            write_effect(parcel, effect)
        }
        Kind::Stereo(effects) => {
            proxy::write_int(parcel, 2)?;
            proxy::write_int(parcel, effects.len() as i32)?;
            for (&id, effect) in effects {
                proxy::write_int(parcel, id)?;
                write_effect(parcel, effect)?;
            }
            Ok(())
        }
        Kind::Sequential { effects, delays } => {
            proxy::write_int(parcel, 3)?;
            proxy::write_int(parcel, effects.len() as i32)?;
            for (effect, &delay) in effects.iter().zip(delays) {
                proxy::write_int(parcel, delay)?;
                write_combined(parcel, effect)?;
            }
            Ok(())
        }
    }
}

fn write_effect(parcel: &mut BorrowedParcel<'_>, effect: &VibrationEffect) -> binder::Result<()> {
    proxy::write_int(parcel, effect.segments().len() as i32)?;
    for segment in effect.segments() {
        let class = match segment {
            Segment::Step { .. } => "android.os.vibrator.StepSegment",
            Segment::Prebaked { .. } => "android.os.vibrator.PrebakedSegment",
            Segment::Primitive { .. } => "android.os.vibrator.PrimitiveSegment",
        };
        crate::native_parcel_owner::value::write_typed_parcelable_value(parcel, Some(segment), class, write_segment)
            .map_err(callback_failure_to_status)?;
    }
    proxy::write_int(parcel, effect.repeat_index())
}

fn write_segment(segment: &Segment, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    let result = (|| match *segment {
        Segment::Step { amplitude, frequency_hz, duration_ms } => {
            proxy::write_int(parcel, 3)?;
            proxy::write_float(parcel, amplitude)?;
            proxy::write_float(parcel, frequency_hz)?;
            proxy::write_int(parcel, duration_ms)
        }
        Segment::Prebaked { effect_id, fallback, strength } => {
            proxy::write_int(parcel, 1)?;
            proxy::write_int(parcel, effect_id)?;
            proxy::write_int(parcel, i32::from(fallback))?;
            proxy::write_int(parcel, strength)
        }
        Segment::Primitive { primitive_id, scale, delay_ms } => {
            proxy::write_int(parcel, 2)?;
            proxy::write_int(parcel, primitive_id)?;
            proxy::write_float(parcel, scale)?;
            proxy::write_int(parcel, delay_ms)
        }
    })();
    result.map_err(status_to_callback_failure)
}
