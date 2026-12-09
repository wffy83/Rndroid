// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.permissioncontroller.role.nativerolecontroller;

import com.android.permissioncontroller.role.nativerolecontroller.INativeRoleControllerCallback;

/** @hide Internal Binder endpoint of the Native PermissionController Role owner. */
oneway interface INativeRoleController {
    void grantDefaultRoles(INativeRoleControllerCallback callback);

    void onAddRoleHolder(String roleName, String packageName, int flags,
            INativeRoleControllerCallback callback);

    void onRemoveRoleHolder(String roleName, String packageName, int flags,
            INativeRoleControllerCallback callback);

    void onClearRoleHolders(String roleName, int flags,
            INativeRoleControllerCallback callback);

    void isApplicationQualifiedForRole(String roleName, String packageName,
            INativeRoleControllerCallback callback);

    void isApplicationVisibleForRole(String roleName, String packageName,
            INativeRoleControllerCallback callback);

    void isRoleVisible(String roleName, INativeRoleControllerCallback callback);
}
