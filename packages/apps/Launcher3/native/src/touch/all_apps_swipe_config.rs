// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AllAppsSwipeController's original curves for Home and the app list.
use crate::{launcher::Launcher, states::state_animation_config::*};
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;

pub(super) const MANUAL_THRESHOLD: f32 = 0.4;

fn clamp(curve: Interpolator, lower: f32, upper: f32) -> Interpolator {
    Interpolator::functional(move |t| {
        if t < lower { 0.0 } else if t > upper { 1.0 } else {
            curve.get_interpolation((t - lower) / (upper - lower))
        }
    })
}

fn map(curve: Interpolator, lower: f32, upper: f32) -> Interpolator {
    Interpolator::functional(move |t| lower + (upper - lower) * curve.get_interpolation(t))
}

fn reverse(curve: Interpolator) -> Interpolator {
    Interpolator::functional(move |t| 1.0 - curve.get_interpolation(1.0 - t))
}

pub(crate) fn apply(launcher: &Launcher, opening: bool, config: &mut StateAnimationConfig)
    -> Result<(), CallbackFailure> {
    let fields = &launcher.class_statics().interpolator_fields;
    let linear = fields.linear();
    let responded_scrim = clamp(linear.clone(), 0.1, 0.5);
    let instant = || Interpolator::functional(|_| 1.0);
    let final_frame = || Interpolator::functional(|t| if t < 1.0 { 0.0 } else { 1.0 });
    let emphasized_accelerate = || Interpolator::cubic(0.3, 0.0, 0.8, 0.15)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure());
    if launcher.device_profile()?.is_tablet {
        let emphasized = launcher.base.load_interpolator(crate::r::ALL_APPS_EMPHASIZED_INTERPOLATOR)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        config.set_interpolator(ANIM_SCRIM_FADE,
            if opening { responded_scrim } else { reverse(responded_scrim) });
        config.set_interpolator(ANIM_ALL_APPS_FADE, if opening { instant() } else { final_frame() });
        if !config.user_controlled {
            config.set_interpolator(ANIM_VERTICAL_PROGRESS, emphasized.clone());
        }
        config.set_interpolator(ANIM_WORKSPACE_SCALE, emphasized.clone());
        config.set_interpolator(ANIM_DEPTH, emphasized);
        return Ok(());
    }
    if !opening && !config.user_controlled {
        config.set_interpolator(ANIM_SCRIM_FADE, reverse(responded_scrim));
        config.set_interpolator(ANIM_ALL_APPS_FADE, clamp(linear, 1.0 - 0.8, 1.0 - 0.5));
        config.set_interpolator(ANIM_WORKSPACE_FADE, instant());
        config.set_interpolator(ANIM_VERTICAL_PROGRESS, emphasized_accelerate()?);
        return Ok(());
    }
    let (start, transition, scale, scrim, apps_fade, vertical_progress) = if config.user_controlled {
        (0.0, MANUAL_THRESHOLD, clamp(linear.clone(), 0.0, MANUAL_THRESHOLD),
            clamp(linear.clone(), 0.117, MANUAL_THRESHOLD),
            clamp(linear.clone(), MANUAL_THRESHOLD, 0.8), linear.clone())
    } else {
        let decelerate = fields.emphasized_decelerate()?;
        (0.1667, 0.3333, clamp(emphasized_accelerate()?, 0.1667, 0.3333),
            clamp(map(linear.clone(), 0.0, 0.8), 0.2642, 0.3333),
            clamp(map(decelerate.clone(), 0.2, 1.0), 0.3333, 0.8333),
            clamp(map(decelerate, 0.4, 1.0), 0.3333, 1.0))
    };
    let step = clamp(final_frame(), 0.0, transition);
    let depth = clamp(map(linear, 0.0, 0.5), start, transition);
    for (property, curve) in [
        (ANIM_DEPTH, depth),
        (ANIM_WORKSPACE_FADE, step.clone()),
        (ANIM_WORKSPACE_SCALE, scale.clone()),
        (ANIM_HOTSEAT_FADE, step.clone()),
        (ANIM_HOTSEAT_SCALE, scale),
        (ANIM_HOTSEAT_TRANSLATE, step),
        (ANIM_SCRIM_FADE, scrim),
        (ANIM_ALL_APPS_FADE, apps_fade),
        (ANIM_VERTICAL_PROGRESS, vertical_progress),
    ] {
        config.set_interpolator(property, if opening { curve } else { reverse(curve) });
    }
    Ok(())
}
