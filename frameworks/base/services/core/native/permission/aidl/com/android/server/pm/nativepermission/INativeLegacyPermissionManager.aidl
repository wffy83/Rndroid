// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** Native Framework boundary published as `legacy_permission`. @hide */
interface INativeLegacyPermissionManager {
    int checkDeviceIdentifierAccess(@nullable String packageName, @nullable String message,
            @nullable String callingFeatureId, int pid, int uid);
    int checkPhoneNumberAccess(@nullable String packageName, @nullable String message,
            @nullable String callingFeatureId, int pid, int uid);

    void applyDefaultPermissionGrant(int policyKind, in String[] packageNames, int userId,
            boolean grant);
}
