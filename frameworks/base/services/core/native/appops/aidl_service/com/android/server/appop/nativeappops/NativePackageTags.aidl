// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide One package entry in AppOps' typed PackageTagsList projection. */
parcelable NativePackageTags {
    String packageName;
    boolean wildcard;
    boolean includeNullAttributionTag;
    String[] attributionTags;
}
