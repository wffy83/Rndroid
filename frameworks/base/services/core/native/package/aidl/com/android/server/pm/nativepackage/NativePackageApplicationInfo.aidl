// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeApplicationResources;

/** @hide Actual public ApplicationInfo fields read from a retained flags-zero PackageInfo. */
parcelable NativePackageApplicationInfo {
    @nullable String name;
    @nullable String packageName;
    int targetSdkVersion;
    /** Original initForUser UID of this SAME PackageInfo's ApplicationInfo. */
    int uid;
    int flags;
    int privateFlags;
    boolean enabled;
    long createTimestamp;
    int labelResourceId;
    @nullable char[] nonLocalizedLabel;
    int iconResourceId;
    @nullable NativeApplicationResources applicationResources;
    /** Category of this same generated ApplicationInfo. */
    int category = -1;
}
