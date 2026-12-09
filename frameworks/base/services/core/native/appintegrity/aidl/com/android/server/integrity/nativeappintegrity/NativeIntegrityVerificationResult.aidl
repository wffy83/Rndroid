// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

// Sent only to the PackageInstaller verification handoff. resultCode is the API-34
// PackageManagerInternal integrity decision: allow=1, reject=0. verificationId is unchanged.
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIntegrityVerificationResult {
    int verificationId;
    int resultCode;
    int loggingResponse;
    boolean causedByAppCertificateRule;
    boolean causedByInstallerRule;
    boolean skippedForRuleProvider;
}
