// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeServiceSharedLibraries;

/** @hide ApplicationInfo values produced from the selected Package and user snapshot. */
parcelable NativeServiceApplicationState {
    boolean enabled;
    int enabledSetting;
    int category;
    int privateFlags;
    int privateFlagsExt;
    @nullable NativeServiceSharedLibraries sharedLibraries;
    @nullable String volumeUuid;
    String scanSourceDir;
    String scanPublicSourceDir;
    String nativeLibraryDir;
    @nullable String secondaryNativeLibraryDir;
    String nativeLibraryRootDir;
    boolean nativeLibraryRootRequiresIsa;
    @nullable String primaryCpuAbi;
    @nullable String secondaryCpuAbi;
    @nullable String[] resourceDirs;
    @nullable String seInfo;
    String seInfoUser;
    boolean hiddenUntilInstalled;
    long createTimestamp;
}
