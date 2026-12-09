// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/**
 * @hide One stale-checked UID-mode request emitted by PermissionController's
 * runtime-permission backup restore.
 *
 * The mode is an AppOps mode only. Permission grants and flags remain with the Permission owner.
 */
parcelable RuntimePermissionBackupAppOpMutation {
    String opName;
    int expectedRawMode;
    int mode;
}
