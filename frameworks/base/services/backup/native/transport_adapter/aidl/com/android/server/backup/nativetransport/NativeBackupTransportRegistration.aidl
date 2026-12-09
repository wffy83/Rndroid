// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.INativeBackupTransportMonitor;
import com.android.server.backup.nativetransport.NativeBackupTransportUiTarget;

parcelable NativeBackupTransportRegistration {
    String transportName;
    String stateDirectoryName;
    String currentDestination;
    @nullable NativeBackupTransportUiTarget configurationUi;
    @nullable NativeBackupTransportUiTarget dataManagementUi;
    @nullable String dataManagementLabel;
    int transportFlags;
    @nullable INativeBackupTransportMonitor monitor;
}
