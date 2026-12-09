// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeAuthenticatorResult;

/** @hide One-shot AccountManager client callback. */
oneway interface INativeAccountResponse {
    void onResult(in NativeAuthenticatorResult result);
    void onError(int errorCode, String errorMessage);
}
