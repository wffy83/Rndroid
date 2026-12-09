// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeApplicationResources;
import com.android.server.pm.nativepackage.NativeServiceMetaData;

/** Package-owned ActivityInfo read fields for Shortcut's original PM Binder calls.
 * Not a LauncherApps LocalService or another package authority/cache. */
parcelable NativeShortcutActivity {
    String packageName;
    String className;
    boolean enabled;
    boolean exported;
    boolean applicationEnabled;
    int applicationFlags;
    @nullable NativeApplicationResources applicationResources;
    NativeServiceMetaData[] metadata;
}
