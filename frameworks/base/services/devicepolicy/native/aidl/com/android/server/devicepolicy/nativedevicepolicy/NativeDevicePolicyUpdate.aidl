// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;

/** @hide Typed policy-update receiver payload. */
parcelable NativeDevicePolicyUpdate {
    int kind;
    int result;
    int userId;
    int targetUserId;
    boolean global;
    String policyKey;
    String adminPackageName;
    @nullable NativeDevicePolicyComponent admin;
}
