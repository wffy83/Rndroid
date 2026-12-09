// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeApplicationResources;
import com.android.server.pm.nativepackage.NativeServiceMetaData;

/** @hide Current ApplicationInfo observable projection. Additional consumers extend this same
 * shared Framework cache value; this is not a separate cache per projected field. */
parcelable NativeApplicationInfo {
    boolean systemApp;
    /** Original ApplicationInfo.isPrivilegedApp privateFlags projection. */
    boolean privilegedApp;
    int uid;
    boolean signedWithPlatformKey;
    @nullable NativeApplicationResources resources;
    @nullable String volumeUuid;
    /** Computer's returned external package name, not the caller's lookup string. */
    String packageName;
    /** Original deprecated ApplicationInfo.versionCode, the low signed 32 bits. */
    int versionCode;
    /** Current parsed ApplicationInfo.targetSdkVersion, including flags=0 lookups. */
    int targetSdkVersion;
    /** ApplicationInfo's construction uptime, retained by ActivityThread's resource-cache
     * update comparison when Notification embeds this exact Package result. */
    long createTimestamp;
    /** Original per-user ApplicationInfo.enabledSetting, not effective manifest enabled. */
    int enabledSetting;
    boolean enabled;
    int flags;
    /** PackageInfoUtils-resolved ApplicationInfo.category. */
    int category = -1;
    /** Original ApplicationInfo.metaData when the caller requests GET_META_DATA. */
    @nullable NativeServiceMetaData[] metadata;
    /** Original ApplicationInfo.isOnBackInvokedCallbackEnabled privateFlagsExt projection. */
    boolean onBackInvokedCallbackEnabled;
}
