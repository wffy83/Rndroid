// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/**
 * @hide One generation-consistent Package identity projection for Native Framework consumers.
 *
 * Code path and package state come from the same immutable Package snapshot as appId, version,
 * target SDK, and image classification. Permission grants and AppOps modes remain in their own
 * authorities and are intentionally absent.
 */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativePackageIdentity {
    String packageName;
    int uid;
    long versionCode;
    int targetSdkVersion;
    String codePath;
    boolean sharedUid;
    boolean systemPackage;
    boolean updatedSystemPackage;
    boolean debuggable;
    boolean profileable;
    boolean profileableFromShell;
    boolean installed;
    boolean instantApp;
    boolean suspended;
    boolean virtualPreload;
    long firstInstallTimeMillis;
}
