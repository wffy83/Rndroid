// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

/** @hide User-owned extras carried opaquely through the Native BroadcastQueue. */
parcelable NativeUserBroadcastPayload {
    int userId;
    boolean hasLegacyUserHandleExtra;
    boolean hasUserExtra;
}
