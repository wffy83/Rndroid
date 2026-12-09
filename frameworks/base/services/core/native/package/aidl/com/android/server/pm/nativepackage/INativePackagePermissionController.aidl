// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.OneTimePackageSnapshot;
import com.android.server.pm.nativepackage.RoleComponentQuery;
import com.android.server.pm.nativepackage.RoleComponentSnapshot;
import com.android.server.pm.nativepackage.RolePackageSnapshot;
import com.android.server.pm.nativepackage.RuntimePermissionBackupRequery;
import com.android.server.pm.nativepackage.RuntimePermissionBackupSnapshot;

/** @hide Internal Package owner surface used only by the Native PermissionController. */
interface INativePackagePermissionController {
    @nullable OneTimePackageSnapshot getOneTimePackageSnapshot(
            int userId, String packageName);

    @nullable RolePackageSnapshot getRolePackageSnapshot(int userId, String packageName);

    RoleComponentSnapshot[] queryRoleComponents(in RoleComponentQuery query);

    RuntimePermissionBackupSnapshot getRuntimePermissionBackupInstalledPackages(int userId);

    RuntimePermissionBackupRequery getRuntimePermissionBackupPackage(
            int userId, String packageName);

    int getRuntimePermissionsVersion(int userId);

    void setRuntimePermissionsVersion(int version, int userId);

    boolean isDeviceUpgrading();

    void replaceRolePreferredActivity(int userId, String action, in String[] categories,
            @nullable String dataScheme, int matchCategory, in String[] candidates,
            String component);
}
