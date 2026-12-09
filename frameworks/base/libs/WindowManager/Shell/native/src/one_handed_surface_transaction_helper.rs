// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedSurfaceTransactionHelper constructor-only resource reads.
use crate::one_handed_settings_util::resources;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
pub(crate) mod framework_resources {
    include!(concat!(env!("OUT_DIR"), "/one_handed_framework_resource_ids.rs"));
}
/// Same original helper fields; no surface transaction is created in its constructor.
pub struct OneHandedSurfaceTransactionHelper {
    _enable_corner_radius: bool,
    _corner_radius: f32,
    _corner_radius_adjustment: f32,
}
impl OneHandedSurfaceTransactionHelper {
    /// Adjustment, radius-minus-adjustment, then enable flag in original order.
    pub fn new(context: &Context) -> Result<Arc<Self>, CallbackFailure> {
        let resources = crate::display_layout::context_resources(context)?;
        let adjustment = resources.dimension_float(framework_resources::ROUNDED_CORNER_RADIUS_ADJUSTMENT)
            .map_err(|original| original.into_callback_failure())?;
        let radius = resources.dimension_float(framework_resources::ROUNDED_CORNER_RADIUS)
            .map_err(|original| original.into_callback_failure())? - adjustment;
        let enabled = resources.boolean(resources::CONFIG_ONE_HANDED_ENABLE_ROUND_CORNER)
            .map_err(|original| original.into_callback_failure())?;
        Ok(Arc::new(Self { _enable_corner_radius: enabled, _corner_radius: radius,
            _corner_radius_adjustment: adjustment }))
    }
}
