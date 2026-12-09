// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

import com.android.server.credentials.nativeowner.NativeCredentialFinalResponse;
import com.android.server.credentials.nativeowner.NativePrepareGetResponse;

/** @hide Native Framework callback for all CredentialManager request families. */
oneway interface INativeCredentialCallback {
    // ActivityManager owns this INativePendingIntent-compatible Binder. The app never receives
    // selector provider data or the Credential request-session capability directly.
    void onPendingIntent(in IBinder pendingIntent);
    void onPrepareResponse(in NativePrepareGetResponse response);
    void onResponse(in NativeCredentialFinalResponse response);
    void onSuccess();
    void onError(String errorType, String message);
}
