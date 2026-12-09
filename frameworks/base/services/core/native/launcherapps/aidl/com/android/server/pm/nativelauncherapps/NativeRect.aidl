// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

/** @hide Integer source bounds passed unchanged to D03/D04 launch dispatch. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeRect {
    int left;
    int top;
    int right;
    int bottom;
}
