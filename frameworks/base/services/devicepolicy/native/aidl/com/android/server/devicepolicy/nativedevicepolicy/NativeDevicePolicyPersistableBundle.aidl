// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyPersistableBundleNode;

/**
 * @hide Owner-specific typed `PersistableBundle` payload for DevicePolicy transfer,
 * initialization, and trust-agent state.  It must not be used for application restrictions.
 */
parcelable NativeDevicePolicyPersistableBundle {
    NativeDevicePolicyPersistableBundleNode[] nodes;
}
