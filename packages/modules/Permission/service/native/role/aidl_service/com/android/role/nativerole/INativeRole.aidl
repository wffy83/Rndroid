// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.role.nativerole;

import com.android.role.nativerole.INativeRoleHoldersChangedListener;
import com.android.role.nativerole.INativeRoleResultCallback;
import com.android.role.nativerole.NativeRoleHolderMutation;

/**
 * @hide Owner-specific Role surface for Native Framework and Native system applications.
 *
 * Java overloads and RemoteCallback Bundles are folded, while caller identity, permissions,
 * user checks, asynchronous completion, holder ordering, and legacy visibility remain in Role.
 */
interface INativeRole {
    boolean isRoleAvailable(String roleName);
    boolean isRoleHeld(String roleName, String packageName);
    String[] getRoleHolders(String roleName, int userId);
    void mutateRoleHolders(in NativeRoleHolderMutation mutation,
            INativeRoleResultCallback callback);

    @nullable String getDefaultApplication(String roleName, int userId);
    void setDefaultApplication(String roleName, @nullable String packageName, int flags,
            int userId, INativeRoleResultCallback callback);

    void addRoleHoldersChangedListener(INativeRoleHoldersChangedListener listener, int userId);
    void removeRoleHoldersChangedListener(INativeRoleHoldersChangedListener listener, int userId);

    boolean isBypassingRoleQualification();
    void setBypassingRoleQualification(boolean bypassing);

    void setRoleNamesFromController(in String[] roleNames);
    /** operation is 0 for add and 1 for remove. */
    boolean mutateRoleHolderFromController(int operation, String roleName, String packageName);
    String[] getHeldRolesFromController(String packageName);

    /** query is 0 for browser and 1 for SMS. */
    @nullable String getLegacyRoleHolder(int query, int userId);
    boolean setLegacyBrowserHolder(@nullable String packageName, int userId);
}
