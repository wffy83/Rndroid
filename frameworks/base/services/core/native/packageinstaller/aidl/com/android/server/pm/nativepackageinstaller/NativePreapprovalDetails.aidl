// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackageinstaller;

@RustDerive(Clone=true, PartialEq=true)
parcelable NativePreapprovalDetails {
    String packageName;
    @nullable byte[] iconPng;
    String label;
    String localeTag;
}
