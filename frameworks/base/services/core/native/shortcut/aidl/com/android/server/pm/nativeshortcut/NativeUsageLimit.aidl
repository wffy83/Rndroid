// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

/** @hide Publisher rate-limit and per-activity capacity snapshot. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeUsageLimit {
    int maxShortcutCountPerActivity;
    int maxShortcutCountPerApp;
    int maxUpdatesPerInterval;
    int remainingCallCount;
    long rateLimitResetTimeMillis;
    int iconMaxWidth;
    int iconMaxHeight;
}
