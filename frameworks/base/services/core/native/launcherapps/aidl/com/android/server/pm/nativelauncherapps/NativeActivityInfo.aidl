// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeComponent;
import com.android.server.pm.nativelauncherapps.NativeApplicationInfo;

/** @hide Package-owned activity facts projected for launcher consumers. */
@RustDerive(Clone=true)
parcelable NativeActivityInfo {
    NativeComponent component;
    int userId;
    int uid;
    boolean enabled;
    boolean exported;
    boolean directBootAware;
    boolean synthetic;
    /** Original ActivityInfo, not a server-rendered label/icon or a later lookup. */
    int flags;
    int labelResourceId;
    @nullable char[] nonLocalizedLabel;
    int iconResourceId;
    NativeApplicationInfo applicationInfo;
    boolean incrementalLoading;
    float incrementalLoadingProgress;
}
