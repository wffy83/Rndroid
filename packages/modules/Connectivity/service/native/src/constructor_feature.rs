// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 ConnectivityService constructor's final feature decision. The original
//! ActivityManager callback registration follows this read only when the result is true.

use native_context_sdk::{Context as NativeApplicationContext};
use native_device_config_read::DeviceConfigInterface;

const TETHERING_NAMESPACE: &str = "tethering";
const DESTROY_FROZEN_SOCKETS_VERSION: &str = "destroy_frozen_sockets_version";
const TETHERING_MODULE: &str = "com.android.tethering";

/// Performs the original `Dependencies.isFeatureEnabled` call at the constructor tail.
/// API 34 satisfies `isAtLeastU`; callers must register the real ActivityManager callback
/// when this returns true, and must not publish the service before that registration.
pub fn should_register_uid_frozen_callback(
    context: &NativeApplicationContext,
    device_config: &dyn DeviceConfigInterface,
) -> Result<bool, native_net_device_config_utils_client::Error> {
    native_net_device_config_utils_client::is_feature_enabled(
        context,
        device_config,
        TETHERING_NAMESPACE,
        DESTROY_FROZEN_SOCKETS_VERSION,
        TETHERING_MODULE,
        false,
    )
}
