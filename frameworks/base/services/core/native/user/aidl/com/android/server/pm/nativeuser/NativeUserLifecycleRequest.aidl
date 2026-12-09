// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

/** @hide D03-to-User lifecycle handoff. */
parcelable NativeUserLifecycleRequest {
    int stage;
    int userId;
}
