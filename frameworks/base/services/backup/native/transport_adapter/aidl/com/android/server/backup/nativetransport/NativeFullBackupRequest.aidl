// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.NativeBackupTransportPackage;

parcelable NativeFullBackupRequest {
    // The API-34 finishBackup() transaction that owns this stream. This is deliberately
    // independent from fullBackupSessionId and is consumed only by finishBackupPass().
    long backupPassId;
    long fullBackupSessionId;
    NativeBackupTransportPackage packageInfo;
    int flags;
}
