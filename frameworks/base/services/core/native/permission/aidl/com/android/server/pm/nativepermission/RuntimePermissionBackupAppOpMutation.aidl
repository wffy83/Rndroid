// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** @hide One stale-checked AppOps UID-mode request emitted by Permission restore planning. */
parcelable RuntimePermissionBackupAppOpMutation {
    String opName;
    int expectedRawMode;
    int mode;
}
