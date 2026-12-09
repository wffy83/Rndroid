// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.NativeBackupRestoreCatalog;
import com.android.server.backup.nativetransport.NativeBackupRestoreDescription;
import com.android.server.backup.nativetransport.NativeBackupTransportPolicy;
import com.android.server.backup.nativetransport.NativeBackupTransportRegistration;
import com.android.server.backup.nativetransport.NativeBackupTransportSchedule;

/** Exactly one result method is invoked for an accepted operation ID. */
oneway interface INativeBackupTransportCallback {
    void onStatus(long operationId, int status);
    void onRegistration(long operationId, in NativeBackupTransportRegistration registration);
    void onSchedule(long operationId, in NativeBackupTransportSchedule schedule);
    void onPolicy(long operationId, in NativeBackupTransportPolicy policy);
    void onRestoreCatalog(long operationId, in NativeBackupRestoreCatalog catalog);
    void onRestoreDescription(long operationId,
            in NativeBackupRestoreDescription description);
}
