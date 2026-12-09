// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.INativeAccountResponse;
import com.android.server.accounts.nativeaccount.NativeAccount;
import com.android.server.accounts.nativeaccount.NativeAccountMutation;
import com.android.server.accounts.nativeaccount.NativeAccountMutationResult;
import com.android.server.accounts.nativeaccount.NativeAccountQuery;
import com.android.server.accounts.nativeaccount.NativeAccountVisibility;
import com.android.server.accounts.nativeaccount.NativeAuthenticatorDescription;
import com.android.server.accounts.nativeaccount.NativeAuthenticatorIntent;
import com.android.server.accounts.nativeaccount.NativeAuthenticatorRequest;
import com.android.server.accounts.nativeaccount.NativePackageVisibility;

/** @hide Coarse typed Native Framework surface for the Account owner. */
interface INativeAccount {
    NativeAccount[] queryAccounts(in NativeAccountQuery query);
    NativeAuthenticatorDescription[] getAuthenticatorTypes(int userId);
    NativeAccountMutationResult mutateAccount(in NativeAccountMutation mutation);

    int getAccountVisibility(in NativeAccount account, String packageName, int userId);
    NativePackageVisibility[] getPackagesAndVisibilityForAccount(
            in NativeAccount account, int userId);
    NativeAccountVisibility[] getAccountsAndVisibilityForPackage(
            String packageName, @nullable String accountType, int userId);

    void beginAuthenticatorSession(in NativeAuthenticatorRequest request,
            in INativeAccountResponse response);
    void finishAuthenticatorSession(in NativeAuthenticatorRequest request,
            in INativeAccountResponse response);
    void copyAccountToUser(in NativeAccount account, int sourceUserId, int targetUserId,
            in INativeAccountResponse response);
    void completeCredentialsPermissionRequest(long sessionId, boolean granted);
    void addSharedAccountsFromParentUser(int parentUserId, int userId, String opPackageName);
    boolean someUserHasAccount(in NativeAccount account);

    boolean hasAccountAccess(in NativeAccount account, @nullable String packageName,
            int uid, int userId);
    @nullable NativeAuthenticatorIntent createRequestAccountAccessIntent(
            in NativeAccount account, String packageName, int userId);
    void updateAccountPermission(in NativeAccount account, String tokenType,
            int uid, boolean value, int userId);
    void onAccountAccessed(String accessId);

    void registerAccountListener(in @nullable String[] accountTypes, String opPackageName);
    void unregisterAccountListener(in @nullable String[] accountTypes, String opPackageName);

    byte[] backupAccountAccessGrants(int userId);
    void restoreAccountAccessGrants(in byte[] payload, int userId);
}
