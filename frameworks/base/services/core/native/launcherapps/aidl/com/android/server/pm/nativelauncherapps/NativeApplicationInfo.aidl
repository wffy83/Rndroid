// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativelauncherapps;

import com.android.server.pm.nativelauncherapps.NativeExtraValue;
import com.android.server.pm.nativepackage.NativeApplicationResources;

/** @hide Package/application state that LauncherApps exposes after Package visibility filtering. */
@RustDerive(Clone=true)
parcelable NativeApplicationInfo {
    char[] packageName;
    int userId;
    int uid;
    long versionCode;
    boolean enabled;
    boolean systemApp;
    boolean updatedSystemApp;
    boolean suspended;
    boolean loading;
    float loadingProgress;
    NativeExtraValue[] suspendedLauncherExtras;
    /** Original generated ApplicationInfo fields, from the same Computer result. */
    int flags;
    int privateFlags;
    int targetSdkVersion;
    long createTimestamp;
    int labelResourceId;
    @nullable char[] nonLocalizedLabel;
    int iconResourceId;
    @nullable NativeApplicationResources applicationResources;
    @nullable char[] name;
}
