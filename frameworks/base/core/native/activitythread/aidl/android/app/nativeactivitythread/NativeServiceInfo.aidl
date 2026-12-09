// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeComponentName;
import android.app.nativeactivitythread.NativeServicePackageInfo;

/** @hide Package-resolved facts required to construct one Native Service. */
parcelable NativeServiceInfo {
    NativeComponentName component;
    String packageName;
    int definingUid;
    String processName;
    int targetSdkVersion;
    int serviceFlags;
    int foregroundServiceType;
    @nullable String permission;
    boolean exported;
    boolean instantApp;
    boolean persistent;
    NativeServicePackageInfo applicationInfo;
}
