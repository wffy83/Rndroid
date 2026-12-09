// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeAccount;

/** @hide Stored/effective visibility for one account. */
parcelable NativeAccountVisibility {
    NativeAccount account;
    int visibility;
}
