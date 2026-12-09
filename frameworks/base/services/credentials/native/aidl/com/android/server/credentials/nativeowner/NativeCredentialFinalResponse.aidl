// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

/** @hide Final opaque Android credential/create result returned by a selected provider entry. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialFinalResponse {
    String type;
    byte[] data;
}
