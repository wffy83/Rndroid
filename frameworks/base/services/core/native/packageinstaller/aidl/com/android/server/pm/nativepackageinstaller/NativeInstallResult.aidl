// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativeInstallResult {
    int sessionId;
    @nullable String packageName;
    int status;
    int legacyStatus;
    @nullable String statusMessage;
    boolean preapproval;
    boolean replacing;
}
