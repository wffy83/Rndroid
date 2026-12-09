// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeHistoricalDiscreteState;

/** @hide One timestamp-coalesced discrete AppOps access. */
parcelable NativeHistoricalDiscreteAccess {
    int opCode;
    int uid;
    String packageName;
    @nullable String attributionTag;
    long accessTimeMillis;
    NativeHistoricalDiscreteState[] states;
}
