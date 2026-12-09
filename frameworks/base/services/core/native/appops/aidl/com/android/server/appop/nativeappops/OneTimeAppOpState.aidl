// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide AppOps-owned permission mapping and raw UID/package/default mode. */
parcelable OneTimeAppOpState {
    String permissionName;
    String opName;
    int mode;
}
