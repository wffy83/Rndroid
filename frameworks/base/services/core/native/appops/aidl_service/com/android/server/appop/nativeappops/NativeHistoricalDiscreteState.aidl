// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeHistoricalDiscreteProxy;

/** @hide One UID-state/op-flag value within a coalesced discrete access. */
parcelable NativeHistoricalDiscreteState {
    int uidState;
    int flags;
    long durationMillis;
    @nullable NativeHistoricalDiscreteProxy proxy;
}
