// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** Ordered SystemConfig split-permission compatibility rule. @hide */
parcelable NativeSplitPermission {
    String splitPermission;
    String[] newPermissions;
    int targetSdk;
}
