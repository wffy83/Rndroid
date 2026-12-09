// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialOption;

/** @hide Provider entry retained by a request session and projected to selector UI. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialEntry {
    String entryType;
    String entryId;
    @nullable String optionId;
    @nullable String credentialType;
    // Credential-owned final-phase mapping. Providers must return this empty; the authority fills
    // the selected option for credential entries and all filtered options for action/auth/remote.
    NativeCredentialOption[] completeOptions;
    byte[] sliceParcel;
    // ActivityManager-owned pending-intent record; Binder handles are never flattened into bytes.
    @nullable IBinder pendingIntent;
    int authenticationStatus;
}
