// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativePackageEvent;

/** @hide Native form of IOnAppsChangedListener; delivery is one-way and ordered by android.bg. */
oneway interface INativeAppsChangedListener {
    void onPackageEvent(in NativePackageEvent event);
}
