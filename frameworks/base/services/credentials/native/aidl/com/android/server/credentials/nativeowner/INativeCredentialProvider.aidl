// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.INativeCredentialProviderCallback;
import com.android.server.credentials.nativeowner.NativeCredentialProviderRequest;

/** @hide Native CredentialProviderService transport bound to a discovered component. */
oneway interface INativeCredentialProvider {
    void onBeginGetCredential(in NativeCredentialProviderRequest request,
            in INativeCredentialProviderCallback callback);
    void onBeginCreateCredential(in NativeCredentialProviderRequest request,
            in INativeCredentialProviderCallback callback);
    void onClearCredentialState(in NativeCredentialProviderRequest request,
            in INativeCredentialProviderCallback callback);
}
