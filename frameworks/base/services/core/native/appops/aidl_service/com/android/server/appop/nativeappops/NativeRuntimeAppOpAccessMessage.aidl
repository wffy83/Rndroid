// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Native projection of RuntimeAppOpAccessMessage. */
parcelable NativeRuntimeAppOpAccessMessage {
    int uid;
    int opCode;
    String packageName;
    @nullable String attributionTag;
    String message;
    int samplingStrategy;
}
