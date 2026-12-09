// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.OneTimeAppOpMutation;
import com.android.server.appop.nativeappops.RoleAppOpState;
import com.android.server.appop.nativeappops.RuntimePermissionBackupAppOpMutation;

/** @hide Internal AppOps owner surface used only by the Native PermissionController. */
interface INativeAppOpsPermissionController {
    void applyOneTimeAppOpBatch(
            int uid, String packageName, in OneTimeAppOpMutation[] mutations);

    /**
     * Atomically applies AppPermissions' requested UID-mode changes only when every raw-mode
     * precondition still matches. AppOps owns validation, delayed persistence, watcher delivery,
     * state publication, and failure. Before publication it also performs AppOpsService's
     * updatePermissionRevokedCompat reverse call through the real Permission owner; it does not
     * otherwise grant permissions or own permission flags. Permission aliases controlled by the
     * same switch are accepted only when their expected and requested modes agree.
     */
    void applyRuntimePermissionBackupAppOpBatch(
            int uid, String packageName, in RuntimePermissionBackupAppOpMutation[] mutations);

    @nullable RoleAppOpState getRoleAppOp(int uid, String packageName, String opName);
    boolean setRoleUidMode(int uid, String packageName, String opName, int mode);
    boolean setRolePackageMode(int uid, String packageName, String opName, int mode);
}
