// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide One optimistic PermissionController grant/flag mutation. */
parcelable OneTimePermissionMutation {
    String name;
    boolean expectedGranted;
    int expectedFlags;
    boolean granted;
    boolean writeGrant;
    int flagMask;
    int flagValues;
}
