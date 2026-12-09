// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide ApplicationInfo paths for LoadedApk, carried in the same cached ApplicationInfo value.
 * No Native code image, VM path, Storage readiness or ModuleInfo state is implied. */
@RustDerive(Clone=true)
parcelable NativeApplicationResources {
    String packageName;
    int uid;
    int targetSdkVersion;
    // Same original ApplicationInfo supports-screens fields from this Package generation.
    int requiresSmallestWidthDp;
    int compatibleWidthLimitDp;
    int largestWidthLimitDp;
    boolean debuggable;
    long packageGeneration;
    @nullable String dataDir;
    @nullable String credentialProtectedDataDir;
    @nullable String deviceProtectedDataDir;
    boolean defaultToDeviceProtectedStorage;
    String baseResourcePath;
    String[] splitResourcePaths;
    String[] sharedLibraryFiles;
    @nullable String[] overlayPaths;
    @nullable int[] baseConfigurationSplits;
}
