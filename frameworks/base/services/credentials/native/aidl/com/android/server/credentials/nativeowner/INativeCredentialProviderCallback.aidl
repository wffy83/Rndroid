// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.INativeCredentialCancellation;
import com.android.server.credentials.nativeowner.NativeCredentialProviderResponse;

/** @hide Callback for exactly one provider begin/clear call. */
oneway interface INativeCredentialProviderCallback {
    void onCancellable(in INativeCredentialCancellation cancellation);
    void onResponse(in NativeCredentialProviderResponse response);
    void onError(String errorType, String message);
}
