// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

/** @hide */
parcelable NativeBackupAgentRestoreFinishedRequest {
    long connectionGeneration;
    long operationGeneration;
    int targetUserId;
    int token;
}
