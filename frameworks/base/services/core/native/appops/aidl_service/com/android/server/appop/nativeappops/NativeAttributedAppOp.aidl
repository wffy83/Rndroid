// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

import com.android.server.appop.nativeappops.NativeAppOpEvent;

/** @hide Native value projection of Android 14 AttributedOpEntry. */
parcelable NativeAttributedAppOp {
    @nullable String attributionTag;
    boolean running;
    NativeAppOpEvent[] accessEvents;
    NativeAppOpEvent[] rejectEvents;
}
