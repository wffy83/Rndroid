// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

import android.os.ParcelFileDescriptor;

/** API-34 IBackupAgent.doFullBackup carrier. Descriptor ownership transfers to the app endpoint. @hide */
parcelable NativeBackupAgentFullBackupRequest {
    long connectionGeneration;
    long operationGeneration;
    int targetUserId;
    int token;
    ParcelFileDescriptor data;
    long quotaBytes;
    int transportFlags;
}
