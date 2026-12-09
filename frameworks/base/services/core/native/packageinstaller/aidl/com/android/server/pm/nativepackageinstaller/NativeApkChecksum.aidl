// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

/** @hide Package-owned API-34 ApkChecksum response. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeApkChecksum {
    @nullable String splitName;
    int type;
    byte[] value;
    @nullable String installerPackageName;
    @nullable byte[] installerCertificate;
}
