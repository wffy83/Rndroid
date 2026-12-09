// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

oneway interface INativeAppIntegrityStatusCallback {
    // AppIntegrityManager.STATUS_SUCCESS=0; STATUS_FAILURE=1.
    void onRuleSetUpdated(int status);
}
