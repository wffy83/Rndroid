// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyPersistableBundle;

/** @hide Typed `ActiveAdmin.TrustAgentInfo` record owned only by DevicePolicy. */
parcelable NativeDevicePolicyTrustAgent {
    NativeDevicePolicyComponent component;
    @nullable NativeDevicePolicyPersistableBundle options;
}
