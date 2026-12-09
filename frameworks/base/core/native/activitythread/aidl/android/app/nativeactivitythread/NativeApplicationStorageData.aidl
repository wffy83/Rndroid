// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide Package/Storage/AppData facts used to construct Native LoadedApk and ContextImpl. */
parcelable NativeApplicationStorageData {
    String packageName;
    int uid;
    int userId;
    long packageGeneration;
    long storageGeneration;
    String dataDir;
    String credentialProtectedDataDir;
    String deviceProtectedDataDir;
    boolean defaultToDeviceProtectedStorage;
    boolean appDataAllowed;
    boolean appDataPathsVerified;
    boolean credentialEncryptedStorageUnlocked;
    boolean credentialProtectedDataPrepared;
    boolean deviceProtectedDataPrepared;
}
