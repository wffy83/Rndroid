// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

/** Package-owned process/SELinux seed from the same snapshot as ProviderInfo. */
parcelable NativeContentProviderProcessSeed {
    String packageName;
    String processName;
    int uid;
    int userId;
    String runtimePath;
    int targetSdkVersion;
    boolean persistent;
    boolean debuggable;
    boolean profileableFromShell;
    boolean systemApp;
    int gwpAsanMode;
    int memtagMode;
    int nativeHeapZeroInitialized;
    String[] deniedPermissions;
    String seInfo;
}
