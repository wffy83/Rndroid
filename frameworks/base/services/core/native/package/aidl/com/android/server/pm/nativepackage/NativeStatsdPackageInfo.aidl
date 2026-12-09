// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/**
 * @hide Atomic PackageInfo projection consumed by StatsCompanion's UID-map protocol.
 *
 * signingCertificateBlob is a sequence of little-endian u32 lengths followed by the exact
 * Signature.toByteArray bytes. It is owner data, not a precomputed StatsD certificate hash.
 */
parcelable NativeStatsdPackageInfo {
    String packageName;
    int uid;
    long versionCode;
    @nullable String versionName;
    String installerPackageName;
    byte[] signingCertificateBlob;
}
