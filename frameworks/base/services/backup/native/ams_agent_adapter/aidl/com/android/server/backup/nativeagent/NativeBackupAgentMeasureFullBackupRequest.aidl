// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

/** API-34 IBackupAgent.doMeasureFullBackup carrier. @hide */
parcelable NativeBackupAgentMeasureFullBackupRequest {
    long connectionGeneration;
    long operationGeneration;
    int targetUserId;
    int token;
    long quotaBytes;
    int transportFlags;
}
