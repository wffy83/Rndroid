// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.sharedstoragebackup.nativeobb;

/** Owner-specific request for one API-34 package OBB full backup. @hide */
parcelable NativeObbBackupRequest {
    long operationId;
    int userId;
    String packageName;
}
