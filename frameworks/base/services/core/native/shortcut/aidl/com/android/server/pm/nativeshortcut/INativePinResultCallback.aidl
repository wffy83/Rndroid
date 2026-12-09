// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

/** @hide IntentSender-equivalent completion for a Native pin request. */
oneway interface INativePinResultCallback {
    void onPinResult(boolean accepted);
}
