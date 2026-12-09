// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.permissioncontroller.permission.nativeonetime;

import android.os.ParcelFileDescriptor;
import com.android.permissioncontroller.permission.nativeonetime.INativePermissionControllerPolicyCallback;
import com.android.permissioncontroller.permission.nativeonetime.INativeRuntimePermissionBackupCallback;

/**
 * Internal user-scoped endpoint of the Native PermissionController service owner.
 *
 * The system_server `android.perm` producer binds the PermissionController component in the
 * service user's context (system user for `PermissionManager`).  Like API-34
 * `IPermissionController`, runtime-permission backup carries its explicit target user separately
 * from that component binding. Runtime-permission backup keeps the original pipe/callback
 * transport; the one-time payload keeps the original package-only shape.
 *
 * @hide
 */
oneway interface INativeOneTimePermissionController {
    void getRuntimePermissionBackup(int userId, in ParcelFileDescriptor pipe);
    void stageAndApplyRuntimePermissionsBackup(int userId, in ParcelFileDescriptor pipe);
    void applyStagedRuntimePermissionBackup(
            String packageName, int userId, in INativeRuntimePermissionBackupCallback callback);
    void grantOrUpgradeDefaultRuntimePermissions(
            in INativePermissionControllerPolicyCallback callback);
    void updateUserSensitiveForApp(
            int uid, in INativePermissionControllerPolicyCallback callback);
    void notifyOneTimePermissionSessionTimeout(String packageName);
}
