// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.sharedstoragebackup.nativeobb;

import android.os.ParcelFileDescriptor;
import com.android.sharedstoragebackup.nativeobb.INativeObbOperationCallback;
import com.android.sharedstoragebackup.nativeobb.NativeObbBackupRequest;
import com.android.sharedstoragebackup.nativeobb.NativeObbRestoreRequest;

/**
 * Native replacement for the API-34 SharedStorageBackup OBB service.
 *
 * The service is exported only by the explicit platform-signed SharedStorageBackup component and
 * remains protected by `android.permission.CONFIRM_FULL_BACKUP`.  Binder implementation also
 * validates the captured caller as UID 1000 before accepting descriptor ownership. @hide
 */
interface INativeObbBackupService {
    boolean isUserReady(int userId);

    oneway void backupObbs(in NativeObbBackupRequest request, in ParcelFileDescriptor output,
            in INativeObbOperationCallback callback);

    oneway void restoreObbFile(in NativeObbRestoreRequest request, in ParcelFileDescriptor input,
            in INativeObbOperationCallback callback);

    void cancelOperation(int userId, long operationId, int reason);

    void stopUser(int userId);
}
