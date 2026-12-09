// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;

/** @hide Persisted device-owner or profile-owner record. */
parcelable NativeDevicePolicyOwner {
    NativeDevicePolicyComponent admin;
    int userId;
    @nullable String name;
    @nullable String remoteBugreportUri;
    @nullable String remoteBugreportHash;
    boolean organizationOwned;
    int deviceOwnerType;
}
