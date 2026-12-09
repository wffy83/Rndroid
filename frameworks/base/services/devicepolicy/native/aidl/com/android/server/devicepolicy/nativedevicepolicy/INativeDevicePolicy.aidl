// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.INativeDevicePolicyCallback;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyBundle;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyAdminProperties;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyEngineRequest;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyLifecycle;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyOwner;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyOwnerProperties;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyPersistableBundle;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyProperty;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyPropertyValue;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyUserProperties;
import com.android.server.devicepolicy.nativedevicepolicy.NativeParcelableResource;

/**
 * @hide Owner-specific DevicePolicy Binder for the native Framework and system applications.
 *
 * Callers never supply a UID.  The service captures Binder identity, resolves component metadata
 * through Package's injected authority, and clears identity at the original AOSP call boundaries.
 */
interface INativeDevicePolicy {
    /** ManagedSubscriptionsPolicy type, selected by the original organization-owned profile. */
    int getManagedSubscriptionsPolicy();
    void setActiveAdmin(in NativeDevicePolicyComponent admin, int userId, boolean refreshing);
    void removeActiveAdmin(in NativeDevicePolicyComponent admin, int userId);
    boolean isAdminActive(in NativeDevicePolicyComponent admin, int userId);

    @nullable NativeDevicePolicyOwner getDeviceOwner();
    @nullable NativeDevicePolicyOwner getProfileOwner(int userId);
    boolean isDeviceOwnerApp(String packageName);
    boolean isProfileOwnerApp(String packageName);
    /** DevicePolicy owner decision consumed by LegacyPermissionManager after its AppOps check. */
    boolean checkDeviceIdentifierAccess(String packageName, int pid, int uid);
    boolean setDeviceOwner(in NativeDevicePolicyOwner owner);
    /** Collapsed transport keeps `userId`, which must match the original calling user. */
    void clearDeviceOwner(String packageName, int userId);
    boolean setProfileOwner(in NativeDevicePolicyOwner owner);
    void setProfileOwnerOrganizationOwned(in NativeDevicePolicyComponent admin, int userId,
            boolean organizationOwned);
    /** Preserves Android's exact active-admin component and derives the target user from Binder. */
    void clearProfileOwner(in NativeDevicePolicyComponent admin);
    void transferOwnership(in NativeDevicePolicyComponent source,
            in NativeDevicePolicyComponent target, int userId,
            in @nullable NativeDevicePolicyPersistableBundle transferExtras);
    @nullable NativeDevicePolicyPersistableBundle getTransferOwnershipBundle();

    void setApplicationRestrictions(in NativeDevicePolicyComponent admin, String packageName,
            int userId, in NativeDevicePolicyBundle restrictions);
    NativeDevicePolicyBundle getApplicationRestrictionsForUser(String packageName, int userId);
    NativeDevicePolicyBundle[] getApplicationRestrictionsPerAdminForUser(String packageName,
            int userId);
    void setUserRestriction(in NativeDevicePolicyComponent admin, int adminUserId,
            int targetUserId, String restriction, boolean enabled, boolean global);
    boolean getUserRestriction(int userId, String restriction);
    /**
     * `admin` authorizes the mutation; `provider` is the independently stored restrictions
     * provider and may be null to clear it.  Restrictions reads this only through its narrow
     * DevicePolicy source after the original caller identity has been captured.
     */
    void setRestrictionsProvider(in NativeDevicePolicyComponent admin,
            in @nullable NativeDevicePolicyComponent provider, int userId);
    @nullable NativeDevicePolicyComponent getRestrictionsProvider(int userId);

    void setAdminProperties(in NativeDevicePolicyAdminProperties request);
    NativeDevicePolicyProperty[] getAdminProperties(in NativeDevicePolicyComponent admin,
            int adminUserId, boolean parent);
    void setUserProperties(in NativeDevicePolicyUserProperties request);
    NativeDevicePolicyProperty[] getUserProperties(in NativeDevicePolicyComponent admin,
            int adminUserId, int targetUserId);
    void setOwnerProperties(in NativeDevicePolicyOwnerProperties request);
    NativeDevicePolicyProperty[] getOwnerProperties(in NativeDevicePolicyComponent admin,
            int ownerUserId);
    void setEnginePolicy(in NativeDevicePolicyEngineRequest request);
    @nullable NativeDevicePolicyPropertyValue getEnginePolicy(
            in NativeDevicePolicyEngineRequest request);

    /** MANAGE_ROLE_HOLDERS-only API-34 DPM role qualification state. */
    void resetDevicePolicyManagementRoleQualification();
    boolean shouldAllowBypassingDevicePolicyManagementRoleQualification();

    /** Internal host callbacks; only the native system-server host may call these. */
    void completeAdminRemoval(in NativeDevicePolicyComponent admin, int userId);
    void onLifecycle(in NativeDevicePolicyLifecycle lifecycle);
    void registerPolicyUpdateCallback(in INativeDevicePolicyCallback callback);
    void unregisterPolicyUpdateCallback(in INativeDevicePolicyCallback callback);
    /** Original getDeviceOwnerComponent(true); caller user comes from Binder identity. */
    @nullable NativeDevicePolicyComponent getDeviceOwnerComponentOnCallingUser();
    /** Original clean-identity, nullable updated resource query. */
    @nullable NativeParcelableResource getString(String stringId);
    /** Original clean-identity source-specific lookup with style-only fallback. */
    @nullable NativeParcelableResource getDrawable(String drawableId, String drawableStyle,
            String drawableSource);
    /** Original getKeyguardDisabledFeatures(null, userId, false) aggregate query. */
    int getKeyguardDisabledFeatures(int userId);
    /** Original getDeviceOwnerComponent(false), with its own permission gate. */
    @nullable NativeDevicePolicyComponent getDeviceOwnerComponentOnAnyUser();
    /** Original getProfileOwnerAsUser, preserving signed user validation. */
    @nullable NativeDevicePolicyComponent getProfileOwnerComponentAsUser(int userId);
    /** Original getMaximumTimeToLock(null, userId, false) over participating admins. */
    long getMaximumTimeToLock(int userId);
    /** Existing per-user secondary lockscreen policy. */
    boolean isSecondaryLockscreenEnabled(int userId);
    void reportFailedPasswordAttempt(int userId);
    void reportSuccessfulPasswordAttempt(int userId);
    void reportKeyguardSecured(int userId);
    void reportKeyguardDismissed(int userId);
}
