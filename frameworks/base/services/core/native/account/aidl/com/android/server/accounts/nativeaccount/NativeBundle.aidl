// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeValue;

/** @hide Typed Native replacement for the Account API's Bundle-shaped payload. */
parcelable NativeBundle {
    NativeValue[] values;
}
