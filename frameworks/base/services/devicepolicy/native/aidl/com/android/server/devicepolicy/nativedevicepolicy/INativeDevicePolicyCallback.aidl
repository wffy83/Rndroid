// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyUpdate;

/** @hide Owner-specific native Framework policy-update callback. */
oneway interface INativeDevicePolicyCallback {
    void onPolicyUpdate(in NativeDevicePolicyUpdate update);
}
