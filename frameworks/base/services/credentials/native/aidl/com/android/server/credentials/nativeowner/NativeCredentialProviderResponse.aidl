// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialEntry;

/** @hide One begin-phase provider response. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialProviderResponse {
    NativeCredentialEntry[] entries;
    @nullable String errorType;
    @nullable String errorMessage;
}
