// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.INativeCredentialCallback;
import com.android.server.credentials.nativeowner.INativeCredentialCancellation;
import com.android.server.credentials.nativeowner.NativeCredentialDescription;
import com.android.server.credentials.nativeowner.NativeCredentialProviderInfo;
import com.android.server.credentials.nativeowner.NativeCredentialRequest;

/**
 * @hide Owner-specific CredentialManager surface for Native Framework and Native system apps.
 * Binder UID/PID, package ownership, user, permissions, and provider validity are authority facts;
 * callers cannot supply their own authorization result.
 */
interface INativeCredentialManager {
    INativeCredentialCancellation executeGetCredential(in NativeCredentialRequest request,
            INativeCredentialCallback callback, String callingPackage);
    INativeCredentialCancellation executePrepareGetCredential(in NativeCredentialRequest request,
            INativeCredentialCallback callback, String callingPackage);
    INativeCredentialCancellation executeCreateCredential(in NativeCredentialRequest request,
            INativeCredentialCallback callback, String callingPackage);
    INativeCredentialCancellation clearCredentialState(in NativeCredentialRequest request,
            INativeCredentialCallback callback, String callingPackage);

    void setEnabledProviders(in String[] primaryProviders, in String[] providers, int userId,
            INativeCredentialCallback callback);
    boolean isEnabledCredentialProviderService(String componentName, String callingPackage);
    NativeCredentialProviderInfo[] getCredentialProviderServices(int userId, int providerFilter);
    NativeCredentialProviderInfo[] getCredentialProviderServicesForTesting(int providerFilter);
    boolean isServiceEnabled();

    void registerCredentialDescriptions(in NativeCredentialDescription[] descriptions,
            String callingPackage);
    void unregisterCredentialDescriptions(in NativeCredentialDescription[] descriptions,
            String callingPackage);
}
