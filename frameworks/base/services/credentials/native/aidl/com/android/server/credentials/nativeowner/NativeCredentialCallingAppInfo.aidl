// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialSigningCertificate;

/** @hide Exact transient projection of API-34 CallingAppInfo/SigningInfo. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialCallingAppInfo {
    String packageName;
    boolean signingInfoAvailable;
    int signatureSchemeVersion;
    boolean multipleSigners;
    NativeCredentialSigningCertificate[] apkContentsSigners;
    NativeCredentialSigningCertificate[] signingCertificateHistory;
    @nullable String origin;
}
