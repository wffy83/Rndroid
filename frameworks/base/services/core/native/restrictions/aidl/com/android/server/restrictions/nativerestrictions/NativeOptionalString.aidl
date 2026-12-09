// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

/** @hide One nullable String array element without using an untyped Bundle payload. */
parcelable NativeOptionalString {
    boolean present;
    @nullable String value;
}
