// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

/** @hide Per-request cancellation transport, matching android.os.ICancellationSignal. */
oneway interface INativeCredentialCancellation {
    void cancel();
}
