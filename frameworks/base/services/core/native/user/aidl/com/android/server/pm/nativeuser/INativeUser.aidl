// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

import com.android.server.pm.nativeuser.NativeUserCreateRequest;
import com.android.server.pm.nativeuser.NativeUserLifecycleRequest;
import com.android.server.pm.nativeuser.NativeUserRecord;
import com.android.server.pm.nativeuser.NativeUserRemovalRequest;
import com.android.server.pm.nativeuser.NativeUserSnapshot;
import com.android.server.pm.nativeuser.NativeUserProperties;

/**
 * @hide Owner-specific User surface for Native Framework and the Native system_server.
 *
 * This deliberately groups only User snapshots, creation/removal transactions, and D03 lifecycle
 * handoffs. It is not a method-for-method replacement for IUserManager; caller identity, Android
 * permissions, cross-user checks, Package-before-User locking, and all external effects remain
 * inside the User authority.
 */
interface INativeUser {
    NativeUserSnapshot getUserSnapshot();
    NativeUserRecord createUser(in NativeUserCreateRequest request);
    int removeUser(in NativeUserRemovalRequest request);
    void dispatchUserLifecycle(in NativeUserLifecycleRequest request);
    /** Single-user public query; permission, partial/removing filtering and name completion
     * remain in User. Missing signed IDs are not invalid-argument failures. */
    @nullable NativeUserRecord findUser(int userId);
    /** Related-user query with original permission, PII and partial/removing semantics. */
    NativeUserRecord[] getProfiles(int userId, boolean enabledOnly);
    /**
     * UserManager.getUserHandles(excludeDying) projection used by system components that must
     * enumerate every real user. The owner retains CREATE_USERS/MANAGE_USERS enforcement and the
     * original partial, dying and pre-created filtering.
     */
    int[] getUserHandles(boolean excludeDying);
    /** Original getProfileType: null for missing user, empty for a non-profile. */
    @nullable String getProfileType(int userId);
    /** Explicit-user restricted query: same-user needs no permission, cross-user needs
     * MANAGE_USERS or CREATE_USERS. Missing/filtered users return false. */
    boolean isRestricted(int userId);
    /** UserManager.getUsers(): exclude partial/pre-created, retain dying users and fill names. */
    NativeUserRecord[] getUsers();
    /** UserManager.getAliveUsers(): same permission/name work, excluding dying users. */
    int[] getAliveUserIds();
    /** UserManager's cache recompute calls this live UserManagerService method. */
    boolean isUserUnlockingOrUnlocked(int userId);
    /** Original UserManager serial query: no permission/name completion; retain partial filtering. */
    int getUserSerialNumber(int userId);
    /** Actual user-0 mode, without permission filtering or default-property substitution. */
    boolean isHeadlessSystemUserMode();
    /** UserManager.getProfileIds(userId, enabledOnly): ID-only query, not getProfiles/PII. */
    int[] getProfileIds(int userId, boolean enabledOnly);
    /** Distinct original UserManager.isUserUnlocked state/Storage-key query. Appended to retain
     * all previously assigned Binder transaction codes. */
    boolean isUserUnlocked(int userId);
    /** Same getUserPropertiesCopy and same Framework properties cache. Permission filtering
     * and partial-user handling remain in User; the old selected query's slot is reused. */
    NativeUserProperties getUserPropertiesCopy(int userId);
    /** Original UserManager.hasUserRestriction(restrictionKey, userId) Binder query. The User
     * owner retains mUserIds existence, profile-group permissions and effective restrictions.
     * Appended to retain all previously assigned transaction codes. */
    boolean hasUserRestriction(String restrictionKey, int userId);
    /** UserManagerService.isQuietModeEnabled: package lock then user lock, false for an
     * absent/non-managed profile; no caller permission or name completion. */
    boolean isQuietModeEnabled(int userId);
    /** Original public profile-parent query; MANAGE_USERS / INTERACT_ACROSS_USERS and
     * nullable getUserInfoLU behavior remain in the User owner, without name completion. */
    @nullable NativeUserRecord getProfileParent(int userId);
    /** Original UserManager.getAliveUsers full named records from the same single users-lock
     * snapshot, not getAliveUserIds followed by separately racing findUser calls. Appended to
     * preserve every existing transaction code. Returned records are owned snapshot values. */
    NativeUserRecord[] getAliveUsers();
    /** Original getUserStartRealtime: Binder caller user, same getUserDataLU/mUsersLock. */
    long getUserStartRealtime();
    /** Original getUserUnlockRealtime: independent live read, not a CE-ready marker. */
    long getUserUnlockRealtime();
    /** Original getMainUserId: QUERY/CREATE/MANAGE_USERS enforcement then FLAG_MAIN and
     * non-removing lookup under the User owner lock; USER_NULL remains signed. */
    int getMainUserId();
    /** Original inverse serial query over mUserIds/getUserInfoLU under mUsersLock.
     * Appended: no pre-existing transaction number changes. */
    int getUserHandle(int serialNumber);
    /** Original badge query; permission/profile group and user-type authority stay User-owned. */
    boolean hasBadge(int userId);
    /** Original badge-label resource ID, not a client-local label/template cache. */
    int getUserBadgeLabelResId(int userId);
    /** Original UserManager.isDemoUser context-user query; User owns the calling-user /
     * MANAGE_USERS check and filtered user lookup. Appended to preserve existing ordinals. */
    boolean isDemoUser(int userId);
}
