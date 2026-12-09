// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

import com.android.server.accounts.nativeaccount.INativeAccountAuthenticatorResponse;
import com.android.server.accounts.nativeaccount.NativeAuthenticatorRequest;

/** @hide Native AccountAuthenticator transport; operation kind selects the AOSP verb. */
oneway interface INativeAccountAuthenticator {
    void execute(in NativeAuthenticatorRequest request,
            in INativeAccountAuthenticatorResponse response);
}
