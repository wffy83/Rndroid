// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeShortcutInfo;

/** @hide One atomic publisher mutation; kind selects the API-34 verb. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeShortcutMutation {
    int kind;
    int userId;
    String packageName;
    @nullable String callingFeatureId;
    NativeShortcutInfo[] shortcuts;
    String[] shortcutIds;
    @nullable String disabledMessage;
    int disabledMessageResourceId;
    boolean forPinRequest;
}
