// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialFinalResponse;
import com.android.server.credentials.nativeowner.NativeCredentialProviderResponse;

/** @hide Parsed selector/provider PendingIntent result returned to the Credential owner. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialUiResult {
    int resultCode;
    @nullable NativeCredentialFinalResponse finalResponse;
    @nullable NativeCredentialProviderResponse authenticationResponse;
    @nullable String errorType;
    @nullable String errorMessage;
}
