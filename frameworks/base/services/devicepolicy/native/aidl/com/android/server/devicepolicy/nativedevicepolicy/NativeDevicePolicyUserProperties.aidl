// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyProperty;

/** @hide Collapsed owner-specific Android 14 DevicePolicyData property mutation. */
parcelable NativeDevicePolicyUserProperties {
    NativeDevicePolicyComponent admin;
    int adminUserId;
    int targetUserId;
    NativeDevicePolicyProperty[] properties;
}
