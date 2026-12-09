// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

/** @hide One coarse Account owner query. */
parcelable NativeAccountQuery {
    int kind;
    int userId;
    @nullable String accountType;
    @nullable String packageName;
    @nullable String opPackageName;
    int packageUid;
    String[] features;
    boolean includeUserManagedNotVisible;
}
