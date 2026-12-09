// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

/**
 * @hide Pre-order node for DevicePolicy's owner-local `PersistableBundle` parcel codec.
 *
 * Only a `PERSISTABLE_BUNDLE` node may have children.  The root is implicit; every root node
 * therefore has `parentIndex == -1` and a non-null key.  `DOUBLE` values retain their IEEE-754
 * Binder representation while native state stores their raw bits for exact equality/recovery.
 */
parcelable NativeDevicePolicyPersistableBundleNode {
    @nullable String key;
    int parentIndex;
    int kind;
    boolean booleanValue;
    int integerValue;
    long longValue;
    double doubleValue;
    @nullable String stringValue;
    @nullable boolean[] booleanArrayValue;
    @nullable int[] integerArrayValue;
    @nullable long[] longArrayValue;
    @nullable double[] doubleArrayValue;
    @nullable String[] stringArrayValue;
}
