// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeAccount;
import com.android.server.accounts.nativeaccount.NativeBundle;

/** @hide One authenticator-backed Account operation or resumed session. */
parcelable NativeAuthenticatorRequest {
    int kind;
    int userId;
    String accountType;
    @nullable NativeAccount account;
    @nullable String authTokenType;
    String[] features;
    @nullable String packageName;
    int callerUid;
    int callerPid;
    boolean expectActivityLaunch;
    boolean notifyOnAuthFailure;
    boolean stripAuthTokenFromResult;
    boolean passwordForwardingAllowed;
    boolean authDetailsRequired;
    boolean updateLastAuthenticatedTime;
    NativeBundle options;
    byte[] encryptedSession;
}
