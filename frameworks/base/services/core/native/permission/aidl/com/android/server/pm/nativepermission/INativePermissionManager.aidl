// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

import android.content.AttributionSourceState;
import com.android.server.pm.nativepermission.INativeOnPermissionsChangeListener;
import com.android.server.pm.nativepermission.NativePermissionDefinition;
import com.android.server.pm.nativepermission.NativePermissionGroup;
import com.android.server.pm.nativepermission.NativeSplitPermission;

/**
 * Coarse typed Native Framework client boundary for the `permissionmgr` owner.
 * This is intentionally not a method-for-method Java facade.
 * @hide
 */
interface INativePermissionManager {
    NativePermissionGroup[] getPermissionGroups();
    @nullable NativePermissionDefinition getPermissionDefinition(
            String permissionName, String operationPackageName);
    NativePermissionDefinition[] queryPermissionDefinitions(@nullable String groupName);
    int checkPackagePermission(@nullable String packageName, @nullable String permissionName, int userId);
    int checkUidPermission(int uid, String permissionName);
    int[] getGidsForUid(int uid);
    String[] getAppOpPermissionPackages(String permissionName);
    NativeSplitPermission[] getSplitPermissions();

    boolean addDynamicPermission(String permissionName, int protectionLevel, int flags,
            @nullable String groupName, String nonLocalizedLabel,
            @nullable String nonLocalizedDescription, boolean asyncWrite);
    void removeDynamicPermission(String permissionName);

    int getPermissionFlags(String packageName, String permissionName, int userId);
    boolean updatePermissionFlags(String packageName, String permissionName, int userId,
            int flagMask, int flagValues, boolean checkAdjustPolicyPermission);
    boolean updatePermissionFlagsForAllApps(int userId, int flagMask, int flagValues);
    boolean grantRuntimePermission(String packageName, String permissionName, int userId);
    boolean revokeRuntimePermission(
            String packageName, String permissionName, int userId, @nullable String reason);
    boolean shouldShowRequestPermissionRationale(
            String packageName, String permissionName, int userId);
    boolean isPermissionRevokedByPolicy(String packageName, String permissionName, int userId);
    String[] getAllowlistedRestrictedPermissions(
            String packageName, int allowlistFlags, int userId);
    boolean setAllowlistedRestrictedPermission(String packageName, String permissionName,
            int allowlistFlags, int userId, boolean allowlisted);
    String[] getAutoRevokeExemptionRequestedPackages(int userId);
    String[] getAutoRevokeExemptionGrantedPackages(int userId);
    boolean setAutoRevokeExempted(String packageName, int userId, boolean exempted);
    boolean isAutoRevokeExempted(String packageName, int userId);

    void startOneTimePermissionSession(
            String packageName, int userId, long timeoutMillis, long killedDelayMillis);
    void stopOneTimePermissionSession(String packageName, int userId);
    void registerAttributionSource(in AttributionSourceState attributionSource);
    boolean isRegisteredAttributionSource(in AttributionSourceState attributionSource);

    void addOnPermissionsChangeListener(in INativeOnPermissionsChangeListener listener);
    void removeOnPermissionsChangeListener(in INativeOnPermissionsChangeListener listener);

    /** One visible group for flags=0 metadata queries; null means absent or caller-hidden. */
    @nullable NativePermissionGroup getPermissionGroup(String groupName);
}
