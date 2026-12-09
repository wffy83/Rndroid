// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import com.android.server.backup.nativetransport.NativeBackupMonitorDataTypeResult;

parcelable NativeBackupTransportMonitorEvent {
    int eventId;
    int category;
    int operationType;
    @nullable String packageName;
    long packageVersion;
    boolean cancelAll;
    @nullable String illegalKey;
    long preflightError;
    @nullable String exceptionText;
    long restoreVersion;
    boolean restoreAnyway;
    boolean policyAllowsApks;
    @nullable String manifestPackageName;
    @nullable String widgetPackageName;
    long oldVersion;
    NativeBackupMonitorDataTypeResult[] dataTypeResults;
}
