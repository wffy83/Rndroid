// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

/** @hide Permission-redacted prepare-get result. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativePrepareGetResponse {
    boolean hasQueryCandidatePermission;
    @nullable String[] credentialResultTypes;
    boolean hasAuthenticationResults;
    boolean hasRemoteResults;
    @nullable IBinder pendingIntent;
}
