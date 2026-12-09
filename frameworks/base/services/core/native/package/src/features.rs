// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package consumes the process-shared Android `SystemConfig` feature authority.

pub use crate::native_system_config::{FeatureRegistry};
#[cfg(not(native_services_image))]
pub use crate::native_system_config::{
    FeatureDeviceLoadError,
    FeatureEnvironment,
    FeatureEnvironmentError,
    FeatureFileWarning,
    FeatureLoad,
    FeatureParseError,
};
