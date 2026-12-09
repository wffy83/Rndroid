// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyProperty;

/** @hide Device-owner-only `OwnersData` mutation for AtomicFile-backed global policy records. */
parcelable NativeDevicePolicyOwnerProperties {
    NativeDevicePolicyComponent admin;
    int ownerUserId;
    NativeDevicePolicyProperty[] properties;
}
