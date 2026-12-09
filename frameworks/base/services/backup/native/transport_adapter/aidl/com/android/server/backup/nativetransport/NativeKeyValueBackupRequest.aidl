// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.NativeBackupTransportPackage;

parcelable NativeKeyValueBackupRequest {
    // The API-34 finishBackup() transaction that owns this key/value operation.
    long backupPassId;
    NativeBackupTransportPackage packageInfo;
    int flags;
}
