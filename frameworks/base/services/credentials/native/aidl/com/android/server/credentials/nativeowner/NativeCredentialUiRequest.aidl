// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialEntry;
import com.android.server.credentials.nativeowner.NativeCredentialRequest;

/** @hide Selector request. Activity/PendingIntent creation remains with the UI/AMS owners. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialUiRequest {
    // Owner-generated RequestSession identity. The AMS/UI consumer uses it to cancel the prior
    // selector PendingIntent before replacing it after an authentication-entry response.
    long sessionId;
    int operation;
    String callingPackage;
    NativeCredentialRequest request;
    NativeCredentialEntry[] entries;
    String[] enabledProviders;
    String[] disabledProviders;
    String[] primaryProviders;
    boolean callerCanSetAllowedProviders;
}
