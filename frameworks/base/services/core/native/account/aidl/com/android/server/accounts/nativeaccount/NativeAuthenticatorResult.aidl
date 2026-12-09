// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeBundle;
import com.android.server.accounts.nativeaccount.NativeAuthenticatorIntent;

/** @hide Authenticator callback result after owner validation. */
parcelable NativeAuthenticatorResult {
    NativeBundle result;
    @nullable NativeAuthenticatorIntent intent;
    boolean hasSessionBundle;
    NativeBundle sessionBundle;
    byte[] encryptedSession;
}
