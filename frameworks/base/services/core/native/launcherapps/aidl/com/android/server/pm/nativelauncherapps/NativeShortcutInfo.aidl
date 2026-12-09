// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeComponent;

/** @hide Launcher-visible Shortcut key/value projection supplied by ShortcutService. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShortcutInfo {
    int userId;
    String id;
    String packageName;
    @nullable NativeComponent activity;
    long lastChangedTimestamp;
    int flags;
    int iconResourceId;
    @nullable String iconUri;
    @nullable String locusId;
    @nullable String startingThemeResourceName;
    boolean removed;
}
