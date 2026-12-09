// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeAccount;

/** @hide One typed entry in an owner-specific Account result/options bundle. */
parcelable NativeValue {
    String key;
    int kind;
    @nullable String stringValue;
    long longValue;
    boolean booleanValue;
    byte[] bytesValue;
    String[] stringArrayValue;
    @nullable NativeAccount accountValue;
    NativeAccount[] accountsValue;
}
