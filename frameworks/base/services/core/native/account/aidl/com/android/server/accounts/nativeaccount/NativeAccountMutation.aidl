// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeAccount;
import com.android.server.accounts.nativeaccount.NativeBundle;
import com.android.server.accounts.nativeaccount.NativePackageVisibility;

/** @hide One atomic Account owner state mutation. */
parcelable NativeAccountMutation {
    int kind;
    int userId;
    @nullable NativeAccount account;
    @nullable String accountType;
    @nullable String newName;
    @nullable String password;
    @nullable String tokenType;
    @nullable String authToken;
    @nullable String key;
    @nullable String value;
    @nullable String packageName;
    int uid;
    int visibility;
    boolean enabled;
    NativeBundle extras;
    NativePackageVisibility[] accountVisibility;
}
