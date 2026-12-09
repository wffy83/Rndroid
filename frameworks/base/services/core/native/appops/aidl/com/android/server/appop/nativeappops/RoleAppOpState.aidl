// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide AppOps-owned raw/default mode snapshot consumed by Android 14 RoleController. */
parcelable RoleAppOpState {
    String opName;
    int rawMode;
    int defaultMode;
}
