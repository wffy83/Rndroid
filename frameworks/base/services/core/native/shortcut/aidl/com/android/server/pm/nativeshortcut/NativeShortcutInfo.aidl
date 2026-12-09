// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeCapabilityBinding;
import com.android.server.pm.nativeshortcut.NativeComponent;
import com.android.server.pm.nativeshortcut.NativeIcon;
import com.android.server.pm.nativeshortcut.NativeIntent;
import com.android.server.pm.nativeshortcut.NativePerson;
import com.android.server.pm.nativeshortcut.NativeValue;

/** @hide Complete owner-side value form of API-34 ShortcutInfo. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShortcutInfo {
    int userId;
    String id;
    String packageName;
    @nullable NativeComponent activity;
    @nullable String shortLabel;
    @nullable String longLabel;
    @nullable String disabledMessage;
    int shortLabelResourceId;
    int longLabelResourceId;
    int disabledMessageResourceId;
    @nullable String shortLabelResourceName;
    @nullable String longLabelResourceName;
    @nullable String disabledMessageResourceName;
    String[] categories;
    NativeIntent[] intents;
    int rank;
    NativeValue[] extras;
    long lastChangedTimestamp;
    int flags;
    @nullable NativeIcon icon;
    @nullable String bitmapPath;
    @nullable String iconResourceName;
    @nullable String iconUri;
    @nullable String locusId;
    @nullable String startingThemeResourceName;
    NativePerson[] persons;
    NativeCapabilityBinding[] capabilityBindings;
    int disabledReason;
    int excludedSurfaces;
    int iconResourceId;
}
