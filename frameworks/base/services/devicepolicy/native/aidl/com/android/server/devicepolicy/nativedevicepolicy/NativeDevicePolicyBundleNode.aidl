// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyOptionalString;

/**
 * @hide A validated pre-order node in an application-restrictions Bundle tree.
 *
 * BUNDLE_ARRAY children are keyless BUNDLE nodes.  This shape remains confined to the
 * DevicePolicy owner and preserves the AOSP Bundle value set without a central Bundle AIDL.
 */
parcelable NativeDevicePolicyBundleNode {
    @nullable String key;
    int parentIndex;
    int kind;
    boolean booleanValue;
    int integerValue;
    long longValue;
    @nullable String stringValue;
    @nullable NativeDevicePolicyOptionalString[] stringArrayValue;
}
