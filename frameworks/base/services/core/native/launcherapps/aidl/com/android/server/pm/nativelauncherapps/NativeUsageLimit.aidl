// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

/** @hide UsageStats app-limit result for the current Recents caller. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeUsageLimit {
    long totalUsageLimitMillis;
    long usageRemainingMillis;
}
