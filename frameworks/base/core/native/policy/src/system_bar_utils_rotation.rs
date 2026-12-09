// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original getStatusBarHeightForRotation calculation. The actual Context
//! adapter supplies its resources lazily, after rotation/cutout reads and Insets
//! rotation, preserving the source's failure and evaluation order.
use native_display_info_sdk::CutoutReference;
use crate::native_graphics_insets::Insets;
use crate::native_system_resources::{ResourceReader, classify_resource_read_failure};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use crate::native_rotation_utils::{delta_rotation, rotate_insets};

/// Original calculation with the same cutout and original Context resources.
/// There is no display/resource cache or default rotation in this utility.
pub fn status_bar_height_for_rotation(cutout: Option<&CutoutReference>, rotation: i32,
    target_rotation: i32, resources: impl FnOnce() -> Result<Resources, CallbackFailure>)
    -> Result<i32, CallbackFailure> {
    let safe = cutout.map_or([0; 4], |cutout| std::array::from_fn(|side| cutout.safe_inset(side)));
    let mut insets = Insets::of(safe[0], safe[1], safe[2], safe[3]);
    let waterfall = cutout.map_or([0; 4], CutoutReference::waterfall_insets);
    let mut waterfall = Insets::of(waterfall[0], waterfall[1], waterfall[2], waterfall[3]);
    if rotation != target_rotation {
        if insets != Insets::none() {
            insets = rotate_insets(Some(&insets), delta_rotation(rotation, target_rotation))?
                .expect("nonnull Insets rotation");
        }
        if waterfall != Insets::none() {
            waterfall = rotate_insets(Some(&waterfall), delta_rotation(rotation, target_rotation))?
                .expect("nonnull Insets rotation");
        }
    }
    let resources = resources()?;
    let reader = ResourceReader::new(&resources);
    let default_size = reader.dimension(super::resources::STATUS_BAR_HEIGHT_DEFAULT)
        .map_err(|cause| classify_resource_read_failure(cause).into_callback_failure())?;
    Ok(insets.top.max(default_size.wrapping_add(waterfall.top)))
}
