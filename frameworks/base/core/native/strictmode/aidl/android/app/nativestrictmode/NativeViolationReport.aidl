// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativestrictmode;

import android.app.nativestrictmode.NativeReportPart;

/** @hide StrictMode's report projection, excluding transient Intent and Java/VM object machinery. */
parcelable NativeViolationReport {
    int stackFingerprint;
    long uptimeMillis;
    int loopViolationNumber;
    int animationsRunning;
    @nullable String broadcastAction;
    int durationMillis = -1;
    long instanceCount = -1;
    String[] tags;
    NativeReportPart[] parts;
    @nullable char[] details;
}
