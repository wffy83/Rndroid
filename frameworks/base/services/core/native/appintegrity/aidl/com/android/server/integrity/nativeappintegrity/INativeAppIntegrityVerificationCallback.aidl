// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

import com.android.server.integrity.nativeappintegrity.NativeIntegrityVerificationResult;

oneway interface INativeAppIntegrityVerificationCallback {
    // This preserves the asynchronous PackageHandler integrity-verification completion edge.
    void onIntegrityVerificationComplete(in NativeIntegrityVerificationResult result);
}
