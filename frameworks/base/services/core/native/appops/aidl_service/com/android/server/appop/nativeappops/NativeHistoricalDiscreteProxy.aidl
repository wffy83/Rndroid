// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Last visible proxy attached to a complete attribution chain. */
parcelable NativeHistoricalDiscreteProxy {
    int uid;
    String packageName;
    @nullable String attributionTag;
}
