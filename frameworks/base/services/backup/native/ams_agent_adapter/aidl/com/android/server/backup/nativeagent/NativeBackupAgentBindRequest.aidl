// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativeagent;

/** @hide */
parcelable NativeBackupAgentBindRequest {
    long connectionGeneration;
    int targetUserId;
    int instantiatedUserId;
    String packageName;
    String processName;
    int packageUid;
    @nullable String backupAgentName;
    String seInfo;
    int backupMode;
    int backupDestination;
    boolean restrictedModeIfNewProcess;
    boolean platformOrSystemUiSingleton;
    boolean sharedUid;
    boolean directBootAware;
    boolean targetUserRunning;
    boolean targetUserUnlocked;
    boolean deviceEncryptedStorageReady;
    boolean credentialEncryptedStorageReady;
}
