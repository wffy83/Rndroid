// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

/** @hide PackageInstaller session projection used for launcher visibility filtering. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeSessionInfo {
    int sessionId;
    int userId;
    int installerUid;
    @nullable String appPackageName;
    boolean active;
    float progress;
}
