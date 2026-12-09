// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.accounts.nativeaccount;

/** @hide AccountAuthenticatorCache service descriptor. */
parcelable NativeAuthenticatorDescription {
    String type;
    String packageName;
    String className;
    int uid;
    int labelId;
    int iconId;
    int smallIconId;
    int accountPreferencesId;
    boolean customTokens;
}
