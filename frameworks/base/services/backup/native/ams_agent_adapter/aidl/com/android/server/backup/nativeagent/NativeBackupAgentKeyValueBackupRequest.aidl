// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

import android.os.ParcelFileDescriptor;

/** API-34 IBackupAgent.doBackup carrier. Descriptor ownership transfers to the app endpoint. @hide */
parcelable NativeBackupAgentKeyValueBackupRequest {
    long connectionGeneration;
    long operationGeneration;
    int targetUserId;
    int token;
    ParcelFileDescriptor oldState;
    ParcelFileDescriptor data;
    ParcelFileDescriptor newState;
    long quotaBytes;
    int transportFlags;
}
