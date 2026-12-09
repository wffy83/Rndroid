// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeShortcutInfo;

/** @hide Native form of LauncherApps.ShortcutChangeCallback. */
oneway interface INativeShortcutChangeListener {
    void onShortcutsAddedOrUpdated(String packageName, int userId,
            in NativeShortcutInfo[] shortcuts);
    void onShortcutsRemoved(String packageName, int userId,
            in NativeShortcutInfo[] shortcuts);
}
