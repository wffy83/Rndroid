// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.NativeBackupTransportPackage;

parcelable NativeRestoreSessionRequest {
    long restoreSessionId;
    long restoreSetToken;
    NativeBackupTransportPackage[] packages;
}
