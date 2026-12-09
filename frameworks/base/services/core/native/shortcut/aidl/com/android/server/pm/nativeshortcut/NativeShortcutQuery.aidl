// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeComponent;

/** @hide Coarse Shortcut owner query used by publisher and launcher consumers. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShortcutQuery {
    int kind;
    int userId;
    int launcherUserId;
    @nullable String packageName;
    String[] shortcutIds;
    String[] locusIds;
    @nullable NativeComponent activity;
    long changedSince;
    int queryFlags;
    int cloneFlags;
    @nullable String callingPackage;
    @nullable String callingFeatureId;
}
