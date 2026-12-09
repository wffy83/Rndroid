// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;
import android.app.nativeactivitythread.NativeApplicationClassInfo;
import android.app.nativeactivitythread.NativeNetworkSecurityConfigInfo;

import android.content.nativecontent.NativeLibraryNamespaceInfo;

/** @hide ServiceInfo.applicationInfo facts for the original LoadedApk miss path. */
parcelable NativeServicePackageInfo {
    long packageGeneration;
    boolean sharedUid;
    String baseCodePath;
    String[] splitNames;
    String[] splitCodePaths;
    String nativeRuntimePath;
    String selectedIsa;
    /** Both null only for resident android/UID1000/system-process framework Service code. */
    @nullable String nativeImagePath;
    @nullable byte[] nativeImageId;
    String dataDir;
    @nullable String credentialProtectedDataDir;
    @nullable String deviceProtectedDataDir;
    boolean defaultToDeviceProtectedStorage;
    boolean systemApp;
    boolean debuggable;
    String baseResourcePath;
    String[] splitResourcePaths;
    String[] sharedLibraryResourcePaths;
    String[] overlayPaths;
    /** True when getSplitPaths(null) uses the isolated base node rather than all split APKs. */
    boolean hasBaseConfigurationSplits;
    int[] baseConfigurationSplitIndices;
    NativeApplicationClassInfo applicationClasses;
    NativeNetworkSecurityConfigInfo networkSecurity;
    NativeLibraryNamespaceInfo nativeLibraries;
}
