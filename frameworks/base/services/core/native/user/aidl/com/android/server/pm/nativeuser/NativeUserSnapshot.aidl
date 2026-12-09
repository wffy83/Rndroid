// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

import com.android.server.pm.nativeuser.NativeUserRecord;

/** @hide Complete point-in-time User owner projection for Native Framework consumers. */
parcelable NativeUserSnapshot {
    NativeUserRecord[] users;
}
