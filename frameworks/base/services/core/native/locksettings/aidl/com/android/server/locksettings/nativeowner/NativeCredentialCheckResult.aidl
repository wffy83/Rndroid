// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.locksettings.nativeowner;

/** The LockPatternUtils checkCredential projection of VerifyCredentialResponse. */
parcelable NativeCredentialCheckResult {
    int responseCode;
    int timeoutMs;
}
