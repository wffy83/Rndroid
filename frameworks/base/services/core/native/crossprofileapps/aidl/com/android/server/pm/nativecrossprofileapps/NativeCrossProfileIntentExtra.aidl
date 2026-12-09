// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativecrossprofileapps;

/**
 * @hide One supported API-34 cross-profile Intent extra.
 *
 * This is deliberately an owner-specific, typed payload rather than a replacement Bundle.  A
 * Native Framework caller must reject a value it cannot represent before issuing the Binder
 * transaction; it must never silently drop an extra while crossing profiles.
 */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCrossProfileIntentExtra {
    String key;
    int kind;
    @nullable String stringValue;
    boolean booleanValue;
    int intValue;
    long longValue;
    double doubleValue;
    byte[] bytesValue;
    String[] stringArrayValue;
    boolean[] booleanArrayValue;
    int[] intArrayValue;
    long[] longArrayValue;
    double[] doubleArrayValue;
}
