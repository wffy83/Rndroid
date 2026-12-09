// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

import com.android.server.pm.nativeshortcut.NativeShortcutInfo;

/** @hide One shortcut pin request prepared for the default launcher. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativePinRequest {
    int requestType;
    int userId;
    String packageName;
    @nullable NativeShortcutInfo shortcut;
    @nullable byte[] appWidgetProviderInfo;
    @nullable byte[] appWidgetExtras;
}
