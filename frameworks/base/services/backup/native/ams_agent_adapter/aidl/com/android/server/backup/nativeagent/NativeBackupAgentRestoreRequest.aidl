// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

import android.os.ParcelFileDescriptor;

/**
 * API-34 doRestoreWithExcludedKeys carrier. Restore has no quota argument; quotaBytes belongs to
 * doBackup/doFullBackup and must not be synthesized on this boundary.
 * @hide
 */
parcelable NativeBackupAgentRestoreRequest {
    long connectionGeneration;
    long operationGeneration;
    int targetUserId;
    int token;
    long sourceVersionCode;
    ParcelFileDescriptor data;
    ParcelFileDescriptor newState;
    String[] excludedKeys;
}
