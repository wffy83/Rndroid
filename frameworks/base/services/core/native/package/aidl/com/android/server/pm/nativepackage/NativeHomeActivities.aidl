// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeActivityInfo;

/** Original getHomeActivities result and ordered out-list from that SAME query. */
parcelable NativeHomeActivities {
    @nullable String homeComponent;
    NativeActivityInfo[] candidates;
}
