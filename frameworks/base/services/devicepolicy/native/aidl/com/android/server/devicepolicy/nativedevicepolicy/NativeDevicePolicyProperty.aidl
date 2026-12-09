// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyPropertyValue;

/** @hide One validated ActiveAdmin or DevicePolicyData XML property; null value clears it. */
parcelable NativeDevicePolicyProperty {
    String name;
    @nullable NativeDevicePolicyPropertyValue value;
}
