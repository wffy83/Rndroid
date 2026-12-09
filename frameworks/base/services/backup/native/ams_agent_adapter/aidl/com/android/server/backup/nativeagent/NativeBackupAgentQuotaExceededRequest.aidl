// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

/** API-34 IBackupAgent.doQuotaExceeded carrier. @hide */
parcelable NativeBackupAgentQuotaExceededRequest {
    long connectionGeneration;
    long operationGeneration;
    int targetUserId;
    int token;
    long backupDataBytes;
    long quotaBytes;
}
