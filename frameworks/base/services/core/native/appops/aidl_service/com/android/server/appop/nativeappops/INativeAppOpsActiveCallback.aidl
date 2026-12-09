// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Oneway active-state callback delivered on the ActivityManager owner thread. */
oneway interface INativeAppOpsActiveCallback {
    void opActiveChanged(int code, int uid, String packageName,
            @nullable String attributionTag, boolean active, int attributionFlags,
            int attributionChainId);
}
