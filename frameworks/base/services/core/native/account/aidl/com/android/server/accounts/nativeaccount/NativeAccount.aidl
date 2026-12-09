// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

/** @hide Native value form of android.accounts.Account. */
parcelable NativeAccount {
    String name;
    String type;
    @nullable String accessId;
}
