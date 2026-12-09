// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

import com.android.server.backup.nativeagent.INativeBackupAgentOperationCallback;
import com.android.server.backup.nativeagent.NativeBackupAgentFullBackupRequest;
import com.android.server.backup.nativeagent.NativeBackupAgentKeyValueBackupRequest;
import com.android.server.backup.nativeagent.NativeBackupAgentMeasureFullBackupRequest;
import com.android.server.backup.nativeagent.NativeBackupAgentQuotaExceededRequest;
import com.android.server.backup.nativeagent.NativeBackupAgentRestoreFileRequest;
import com.android.server.backup.nativeagent.NativeBackupAgentRestoreFinishedRequest;
import com.android.server.backup.nativeagent.NativeBackupAgentRestoreRequest;

/**
 * Package-specific Native BackupAgent endpoint. OBB bytes never use this interface.
 *
 * API-34 IBackupAgent calls are synchronous Binder transactions even though their completion is
 * separately reported through the callback. Keeping that dispatch error observable is required
 * for task result precedence after the app's finally callback has run.
 * @hide
 */
interface INativeBackupAgent {
    void doBackup(in NativeBackupAgentKeyValueBackupRequest request,
            INativeBackupAgentOperationCallback callback);
    void doFullBackup(in NativeBackupAgentFullBackupRequest request,
            INativeBackupAgentOperationCallback callback);
    void doMeasureFullBackup(in NativeBackupAgentMeasureFullBackupRequest request,
            INativeBackupAgentOperationCallback callback);
    void doQuotaExceeded(in NativeBackupAgentQuotaExceededRequest request,
            INativeBackupAgentOperationCallback callback);
    void doRestore(in NativeBackupAgentRestoreRequest request,
            INativeBackupAgentOperationCallback callback);
    void doRestoreFile(in NativeBackupAgentRestoreFileRequest request,
            INativeBackupAgentOperationCallback callback);
    void doRestoreFinished(in NativeBackupAgentRestoreFinishedRequest request,
            INativeBackupAgentOperationCallback callback);
}
