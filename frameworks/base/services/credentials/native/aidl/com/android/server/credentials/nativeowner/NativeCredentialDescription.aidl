// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialEntry;

/** @hide One process-lifetime CredentialDescription registry item. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialDescription {
    // Android's CredentialDescription equality is its credential type plus this key set.  The
    // entries deliberately do not participate in registry identity.
    String type;
    String[] supportedElementKeys;
    NativeCredentialEntry[] credentialEntries;
}
