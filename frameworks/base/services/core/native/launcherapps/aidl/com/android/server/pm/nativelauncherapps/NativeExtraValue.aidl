// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

/** @hide Typed PersistableBundle value; this avoids a cross-owner Bundle container. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeExtraValue {
    String key;
    int kind;
    @nullable String stringValue;
    int intValue;
    long longValue;
    double doubleValue;
    boolean booleanValue;
    byte[] bytesValue;
    int[] intArrayValue;
    long[] longArrayValue;
    double[] doubleArrayValue;
    boolean[] booleanArrayValue;
    String[] stringArrayValue;
    NativeExtraValue[] bundleValue;
}
