// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Native projection of one AppOps UID/package/attribution target. */
parcelable NativeAppOpTarget {
    int uid;
    @nullable String packageName;
    @nullable String attributionTag;
}
