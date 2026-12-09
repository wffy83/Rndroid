// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeApplicationResources;

/** Same selected ActivityInfo fields from one captured Package Computer. */
parcelable NativeActivityInfo {
    String packageName;
    String name;
    int configChanges;
    boolean enabled;
    boolean applicationEnabled;
    boolean applicationInstalled;
    /** ActivityInfo used by the original per-user GET_META_DATA query. */
    int flags;
    boolean exported;
    boolean directBootAware;
    int labelResourceId;
    @nullable char[] nonLocalizedLabel;
    int iconResourceId;
    int applicationUid;
    int applicationFlags;
    int applicationPrivateFlags;
    int targetSdkVersion;
    long applicationCreateTimestamp;
    @nullable char[] applicationName;
    int applicationLabelResourceId;
    @nullable char[] applicationNonLocalizedLabel;
    int applicationIconResourceId;
    @nullable NativeApplicationResources applicationResources;
}
