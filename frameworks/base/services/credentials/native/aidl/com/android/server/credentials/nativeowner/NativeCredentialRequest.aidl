// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialOption;

/** @hide Folded request parcel shared by get, prepare-get, create, and clear transactions. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialRequest {
    int operation;
    String type;
    byte[] data;
    byte[] candidateQueryData;
    NativeCredentialOption[] options;
    @nullable String origin;
    boolean alwaysSendAppInfoToProvider;
    boolean systemProviderRequired;
}
