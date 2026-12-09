// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.NativeAuthenticatorResult;

/** @hide One-shot/continued response supplied to an authenticator service. */
oneway interface INativeAccountAuthenticatorResponse {
    void onResult(in NativeAuthenticatorResult result);
    void onRequestContinued();
    void onError(int errorCode, String errorMessage);
}
