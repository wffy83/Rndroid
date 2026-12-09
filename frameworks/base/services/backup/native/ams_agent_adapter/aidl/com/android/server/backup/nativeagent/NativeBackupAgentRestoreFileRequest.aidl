// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

import android.os.ParcelFileDescriptor;

/** @hide */
parcelable NativeBackupAgentRestoreFileRequest {
    long connectionGeneration;
    long operationGeneration;
    int targetUserId;
    int token;
    ParcelFileDescriptor data;
    long size;
    int type;
    String domain;
    String path;
    long mode;
    long modifiedTimeSeconds;
}
