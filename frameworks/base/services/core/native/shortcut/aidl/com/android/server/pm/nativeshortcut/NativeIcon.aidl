// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

/** @hide Shortcut icon descriptor or encoded owner result. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIcon {
    int kind;
    int resourceId;
    @nullable String resourcePackage;
    @nullable String uri;
    byte[] encodedData;
    int width;
    int height;
    boolean adaptive;
}
