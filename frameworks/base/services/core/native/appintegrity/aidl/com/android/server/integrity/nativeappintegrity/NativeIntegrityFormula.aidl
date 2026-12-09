// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIntegrityFormula {
    // One node in a pre-order formula encoding. API 34 IntegrityFormula tags: compound=0,
    // string=1, long=2, boolean=3, installer-allowed-by-manifest=4. A compound's childCount
    // consumes that many complete following subtrees. This is deliberately flat because AIDL
    // structured parcelables cannot recursively contain themselves.
    int tag;
    int key;
    int operator;
    @nullable String stringValue;
    boolean hashedValue;
    long longValue;
    boolean booleanValue;
    int connector;
    int childCount;
}
