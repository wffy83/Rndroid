// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/** The single NMS fixNotification ApplicationInfo projected for Assistant recoverBuilder. */
parcelable NativeBuilderApplicationInfoValue {
    String packageName;
    int uid;
    int targetSdk;
    boolean debuggable;
    long createTimestamp;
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
