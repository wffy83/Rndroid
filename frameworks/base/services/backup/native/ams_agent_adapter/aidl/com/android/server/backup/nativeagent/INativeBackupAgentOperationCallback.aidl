// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

/**
 * Backup OperationStorage-owned one-shot callback. The stub validates calling UID/PID and both
 * generations before clearing identity; a timeout/duplicate/late ACK is ignored.
 * @hide
 */
oneway interface INativeBackupAgentOperationCallback {
    void operationComplete(int targetUserId, int token, long operationGeneration, long result);
}
