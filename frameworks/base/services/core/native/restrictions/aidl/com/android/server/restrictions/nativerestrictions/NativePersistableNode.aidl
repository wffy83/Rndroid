// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

import com.android.server.restrictions.nativerestrictions.NativeOptionalString;

/** @hide One pre-order node in a PersistableBundle payload used by Restrictions requests. */
parcelable NativePersistableNode {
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
    @nullable NativeOptionalString[] stringArrayValue;
}
