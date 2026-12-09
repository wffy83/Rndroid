// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

// Package and PackageInstaller produce this only after their normal APK parsing, signing and
// source-stamp verification.  The App Integrity owner evaluates those authoritative facts; it
// never reparses an APK or substitutes a package/signing implementation.
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIntegrityInstallRequest {
    int verificationId;
    String packageName;
    @nullable String initiatingPackageName;
    int installerUid;
    int originatingUid;
    // False for a structurally invalid verification handoff (the API 34 equivalent of a null,
    // unsupported, missing or unreadable installation path). This follows the reject path.
    boolean integrityInputValid;
    // False when the verified APK/signing/manifest producer could not obtain API 34 integrity
    // metadata. The service then follows the original parse-failure allow path.
    boolean packageMetadataAvailable;
    long versionCode;
    boolean preInstalled;
    // SHA-256 X.509 DER fingerprints, uppercase hexadecimal, in Package signing order.
    String[] appCertificateHashes;
    // Current signer hashes followed by applicable proof-of-rotation signer hashes.
    String[] appCertificateLineageHashes;
    // Raw manifest android:allowed-installers value. This owner applies the API 34 comma/pipe
    // parser and package-name normalization; Package only supplies its verified manifest fact.
    @nullable String allowedInstallers;
    boolean sourceStampPresent;
    boolean sourceStampVerified;
    @nullable String sourceStampCertificateHash;
}
