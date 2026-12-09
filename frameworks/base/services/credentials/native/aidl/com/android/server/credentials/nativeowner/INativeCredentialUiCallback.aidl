// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialUiResult;

/** @hide Per-session selector result capability, equivalent to API-34's ResultReceiver. */
oneway interface INativeCredentialUiCallback {
    void onSelection(String providerComponent, String entryType, String entryId,
            in NativeCredentialUiResult result);
    void onCancellation(boolean userCancellation);
    void onInvocationFailure();
}
