// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Native value projection of Android 14 OpEventProxyInfo. */
parcelable NativeAppOpProxyInfo {
    int uid;
    @nullable String packageName;
    @nullable String attributionTag;
}
