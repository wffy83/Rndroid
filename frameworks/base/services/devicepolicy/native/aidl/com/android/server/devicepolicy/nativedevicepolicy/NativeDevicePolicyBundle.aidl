// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyBundleNode;

/** @hide Typed application restrictions payload owned by DevicePolicy. */
parcelable NativeDevicePolicyBundle {
    NativeDevicePolicyBundleNode[] nodes;
}
