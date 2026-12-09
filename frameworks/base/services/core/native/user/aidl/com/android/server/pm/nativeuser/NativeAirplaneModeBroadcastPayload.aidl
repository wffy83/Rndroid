// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

/** @hide Exact state extra for UserRestrictionsUtils' airplane-mode broadcast. */
parcelable NativeAirplaneModeBroadcastPayload {
    boolean state;
}
