// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Folded Native equivalent of Android 14 SyncNotedAppOp. */
parcelable NativeAppOpResult {
    int mode;
    int code;
    @nullable String attributionTag;
    @nullable String packageName;
}
