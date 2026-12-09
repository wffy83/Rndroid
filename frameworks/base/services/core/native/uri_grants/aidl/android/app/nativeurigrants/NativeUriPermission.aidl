// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeurigrants;
parcelable NativeUriPermission {
    String uri;
    String sourcePackage;
    String targetPackage;
    int modeFlags;
    long persistedTime;
}
