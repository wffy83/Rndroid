// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

/** @hide One nullable String array element without an untyped Bundle transport. */
parcelable NativeDevicePolicyOptionalString {
    boolean present;
    @nullable String value;
}
