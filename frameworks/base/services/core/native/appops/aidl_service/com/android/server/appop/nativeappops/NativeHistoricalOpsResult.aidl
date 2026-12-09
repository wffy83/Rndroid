// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeHistoricalAggregateEntry;
import com.android.server.appop.nativeappops.NativeHistoricalDiscreteAccess;

/** @hide Native historical result; a nullable callback result represents AOSP's empty Bundle. */
parcelable NativeHistoricalOpsResult {
    long beginTimeMillis;
    long endTimeMillis;
    NativeHistoricalAggregateEntry[] aggregateEntries;
    NativeHistoricalDiscreteAccess[] discreteAccesses;
}
