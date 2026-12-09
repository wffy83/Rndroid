// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeAccount;
import com.android.server.accounts.nativeaccount.NativeBundle;

/** @hide Result of an atomic Account mutation. */
parcelable NativeAccountMutationResult {
    boolean changed;
    @nullable NativeAccount account;
    @nullable String stringValue;
    int intValue;
    NativeBundle result;
}
