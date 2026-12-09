// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

/** @hide One Package-owned certificate projection used by CallingAppInfo. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialSigningCertificate {
    byte[] encodedCertificate;
    int capabilities;
}
