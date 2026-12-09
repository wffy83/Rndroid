// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

/** Package/D05-owned inputs consumed by one SDK provider load in the sandbox process. */
parcelable NativeSdkLoadRequest {
    String clientPackageName;
    String sdkName;
    String providerPackageName;
    String providerEntrypoint;
    String nativeLibraryPath;
    long versionCode;
    @nullable String ceDataDir;
    @nullable String deDataDir;
    byte[] parameters;
}
