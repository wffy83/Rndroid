// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeComponent;
import com.android.server.pm.nativelauncherapps.NativeRect;

/** @hide Narrow Intent value used only by LauncherApps-to-D03 operations. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeIntent {
    @nullable String action;
    @nullable String dataUri;
    @nullable String mimeType;
    @nullable String packageName;
    @nullable NativeComponent component;
    String[] categories;
    int flags;
    @nullable String referrerUri;
    int applicationUid;
    @nullable NativeRect sourceBounds;
}
