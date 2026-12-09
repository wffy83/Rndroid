// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide One package selected for BinderCallsStats' API-34 work-source trustlist. */
parcelable NativeBinderCallsStatsPackage {
    String packageName;
    int uid;
}
