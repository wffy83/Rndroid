// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.rollback.nativerollback;

import com.android.server.rollback.nativerollback.INativeRollbackStatusCallback;
import com.android.server.rollback.nativerollback.NativeRollbackInfo;
import com.android.server.rollback.nativerollback.NativeVersionedPackage;

interface INativeRollbackManager {
    NativeRollbackInfo[] getAvailableRollbacks();
    NativeRollbackInfo[] getRecentlyCommittedRollbacks();
    void commitRollback(int rollbackId, in NativeVersionedPackage[] causePackages,
            String callerPackageName, INativeRollbackStatusCallback statusCallback);

    void snapshotAndRestoreUserData(String packageName, in int[] userIds, int appId,
            long ceDataInode, String seInfo, int token);
    int notifyStagedSession(int parentSessionId);

    void reloadPersistedData();
    void expireRollbackForPackage(String packageName);
    void blockRollbackManager(long millis);
}
