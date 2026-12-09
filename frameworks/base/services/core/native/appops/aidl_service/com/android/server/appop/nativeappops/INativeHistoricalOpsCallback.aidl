// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeHistoricalOpsResult;

/** @hide Oneway callback delivered from the ActivityManager owner thread. */
oneway interface INativeHistoricalOpsCallback {
    void onHistoricalOps(in @nullable NativeHistoricalOpsResult result);
}
