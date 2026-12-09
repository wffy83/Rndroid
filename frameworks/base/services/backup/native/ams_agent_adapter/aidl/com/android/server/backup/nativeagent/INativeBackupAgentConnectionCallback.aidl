// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

import com.android.server.backup.nativeagent.INativeBackupAgent;

/**
 * AMS BackupRecord-owned create result. The stub validates the calling app UID, requested package,
 * target user and current ProcessRecord start sequence before clearing identity and notifying
 * Backup as SYSTEM_UID.
 * @hide
 */
oneway interface INativeBackupAgentConnectionCallback {
    void agentCreated(long connectionGeneration, int targetUserId, String packageName,
            INativeBackupAgent agent);
    void agentCreateFailed(long connectionGeneration, int targetUserId, String packageName,
            String detail);
}
