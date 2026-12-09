// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide One optimistic PermissionController UID-mode mutation. */
parcelable OneTimeAppOpMutation {
    String opName;
    int expectedMode;
    int mode;
}
