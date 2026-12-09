// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Oneway noted-operation callback delivered on the ActivityManager owner thread. */
oneway interface INativeAppOpsNotedCallback {
    void opNoted(int code, int uid, String packageName, @nullable String attributionTag,
            int flags, int result);
}
