// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialCallingAppInfo;
import com.android.server.credentials.nativeowner.NativeCredentialOption;

/** @hide Query/final request delivered to one discovered provider. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialProviderRequest {
    long sessionId;
    int operation;
    @nullable NativeCredentialCallingAppInfo callingAppInfo;
    String type;
    byte[] data;
    NativeCredentialOption[] options;
    boolean includeCallingAppInfo;
}
