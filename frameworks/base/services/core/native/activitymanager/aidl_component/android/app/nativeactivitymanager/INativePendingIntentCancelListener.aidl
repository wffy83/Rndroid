// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitymanager;

/** @hide Process-side PendingIntent cancellation callback. */
oneway interface INativePendingIntentCancelListener {
    void onCancelled();
}
