// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

/** @hide Stored/effective visibility for one package. */
parcelable NativePackageVisibility {
    String packageName;
    int visibility;
}
