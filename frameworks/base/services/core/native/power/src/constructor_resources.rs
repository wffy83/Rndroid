// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The brightness reads in PowerManagerService's original constructor, before suspend blockers.
use crate::native_power::PowerError;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_brightness_conversion_client::int_to_float;

pub(in crate::native_power) mod r { include!(concat!(env!("OUT_DIR"), "/power_constructor_resource_ids.rs")); }
use r::*;

pub(in crate::native_power) fn brightness(context: &NativeApplicationContext) -> Result<[f32; 5], PowerError> {
    // All five floats are read before any fallback integer, in the original order. A read
    // error is not the -2 sentinel; neither NaN nor an arbitrary negative float is a fallback.
    let float = |id| context.context_float(id)
        .map_err(|error| PowerError::Environment(error.message));
    let integer = |id| context.context_integer(id).map_err(PowerError::Environment);
    let min = float(CONFIG_SCREENBRIGHTNESSSETTINGMINIMUMFLOAT)?;
    let max = float(CONFIG_SCREENBRIGHTNESSSETTINGMAXIMUMFLOAT)?;
    let default = float(CONFIG_SCREENBRIGHTNESSSETTINGDEFAULTFLOAT)?;
    let doze = float(CONFIG_SCREENBRIGHTNESSDOZEFLOAT)?;
    let dim = float(CONFIG_SCREENBRIGHTNESSDIMFLOAT)?;
    let (min, max, default) = if min == -2.0 || max == -2.0 || default == -2.0 {
        // One invalid primary float selects ALL THREE integer values, not only that entry.
        (int_to_float(integer(CONFIG_SCREENBRIGHTNESSSETTINGMINIMUM)?),
         int_to_float(integer(CONFIG_SCREENBRIGHTNESSSETTINGMAXIMUM)?),
         int_to_float(integer(CONFIG_SCREENBRIGHTNESSSETTINGDEFAULT)?))
    } else { (min, max, default) };
    let doze = if doze == -2.0 {
        int_to_float(integer(CONFIG_SCREENBRIGHTNESSDOZE)?)
    } else { doze };
    let dim = if dim == -2.0 {
        int_to_float(integer(CONFIG_SCREENBRIGHTNESSDIM)?)
    } else { dim };
    Ok([min, max, default, dim, doze])
}
