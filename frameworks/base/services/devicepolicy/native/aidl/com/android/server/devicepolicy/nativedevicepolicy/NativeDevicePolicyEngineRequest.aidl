// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyPropertyValue;

/** @hide A typed DevicePolicyEngine key, scope, and set/clear value. */
parcelable NativeDevicePolicyEngineRequest {
    NativeDevicePolicyComponent admin;
    int adminUserId;
    int targetUserId;
    boolean global;
    String identifier;
    @nullable String keyArgument;
    @nullable NativeDevicePolicyPropertyValue value;
}
