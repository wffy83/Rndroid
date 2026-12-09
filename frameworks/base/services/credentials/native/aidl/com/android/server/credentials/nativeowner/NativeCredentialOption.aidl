// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

/** @hide Native projection of one API-34 CredentialOption. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialOption {
    // Empty on a client request. Credential replaces it with the per-provider BeginGet option id.
    String queryId;
    String type;
    byte[] candidateQueryData;
    byte[] credentialRetrievalData;
    // `false` represents an absent SUPPORTED_ELEMENT_KEYS bundle field. `true` with an empty
    // array is an explicit empty key set and must use the CredentialDescription registry.
    boolean hasSupportedElementKeys;
    String[] supportedElementKeys;
    String[] allowedProviders;
    boolean systemProviderRequired;
}
