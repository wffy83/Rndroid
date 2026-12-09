// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

import com.android.server.pm.nativepermission.OneTimePermissionMutation;
import com.android.server.pm.nativepermission.OneTimePermissionState;
import com.android.server.pm.nativepermission.RolePermissionState;
import com.android.server.pm.nativepermission.RolePermissionRelation;
import com.android.server.pm.nativepermission.RoleSplitPermission;
import com.android.server.pm.nativepermission.RuntimePermissionBackupAppOpMutation;
import com.android.server.pm.nativepermission.RuntimePermissionBackupAppOpState;
import com.android.server.pm.nativepermission.RuntimePermissionBackupPermissionState;
import com.android.server.pm.nativepermission.RuntimePermissionBackupRestoreMutation;

/** @hide Internal Permission owner surface used only by the Native PermissionController. */
interface INativePermissionControllerBackend {
    /**
     * Reads UID-owned permission state only after Package revalidates the exact timeout package,
     * user, appId, and requested-permission set. packageName is never inferred from a shared UID.
     */
    OneTimePermissionState[] getOneTimePermissionSnapshot(
            int userId, int appId, String packageName, in String[] permissionNames);

    /**
     * Atomically commits one controller persist batch after repeating the same live Package
     * revalidation and preflighting the exact package/user listener identity.
     */
    boolean applyOneTimePermissionBatch(
            int userId, int appId, String packageName,
            in OneTimePermissionMutation[] mutations);

    /**
     * Permission-owned portion of API-34 PermissionController BackupHelper's live package
     * projection. Package identity is rechecked by Permission for this call; AppOps facts are
     * deliberately not included.
     */
    RuntimePermissionBackupPermissionState[] getRuntimePermissionBackupPermissionSnapshot(
            int userId, int uid, String packageName, in String[] requestedPermissionNames);

    /** Ordered SystemConfig split rules from PermissionManager.getSplitPermissions(). */
    RoleSplitPermission[] getRuntimePermissionBackupSplitPermissions();

    /**
     * Commits Permission's stale-checked portion of one staged BackupHelper restore and returns
     * only the AppOps UID-mode requests which the PermissionController must submit to AppOps.
     * AppOps remains responsible for raw-mode validation, persistence, watchers, and mutation.
     */
    RuntimePermissionBackupAppOpMutation[] applyRuntimePermissionBackupRestore(
            int userId, int uid, String packageName, in String[] requestedPermissionNames,
            in RuntimePermissionBackupRestoreMutation[] mutations,
            in RuntimePermissionBackupAppOpState[] appOpStates);

    RolePermissionState[] getRolePermissionSnapshot(
            int userId, String packageName, in String[] permissionNames);
    RolePermissionRelation[] getRolePermissionRelations();
    RoleSplitPermission[] getRoleSplitPermissions();
    boolean grantRolePermission(int userId, String packageName, String permissionName);
    boolean revokeRolePermission(int userId, String packageName, String permissionName);
    boolean updateRolePermissionFlags(
            int userId, String packageName, String permissionName, int flagMask, int flagValues);
    boolean setRoleSystemRestrictionExempt(
            int userId, String packageName, String permissionName, boolean exempt);
}
