// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.sharedstoragebackup.nativeobb;

/** Validated metadata for one `apps/<package>/obb/<path>` archive entry. @hide */
parcelable NativeObbRestoreRequest {
    long operationId;
    int userId;
    String packageName;
    long fileSize;
    int fileType;
    String relativePath;
    long mode;
    long modifiedTimeSeconds;
}
