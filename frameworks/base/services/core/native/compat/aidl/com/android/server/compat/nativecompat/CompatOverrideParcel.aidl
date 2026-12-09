// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.compat.nativecompat;

/** @hide One package/change override in a batched Native PlatformCompat mutation. */
parcelable CompatOverrideParcel {
    String packageName;
    long changeId;
    long minVersionCode;
    long maxVersionCode;
    boolean enabled;
}
