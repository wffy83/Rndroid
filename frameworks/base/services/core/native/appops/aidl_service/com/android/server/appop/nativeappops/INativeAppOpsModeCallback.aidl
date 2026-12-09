// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.appop.nativeappops;

/** @hide Oneway mode-change callback delivered on the ActivityManager owner thread. */
oneway interface INativeAppOpsModeCallback {
    void opChanged(int op, int uid, @nullable String packageName);
}
