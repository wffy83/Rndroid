// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeAppOpProxyInfo;

/** @hide Native value projection of one Android 14 NoteOpEvent map entry. */
parcelable NativeAppOpEvent {
    int uidState;
    int flags;
    long noteTimeMillis;
    long durationMillis;
    @nullable NativeAppOpProxyInfo proxy;
}
