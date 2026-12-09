// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeComponentName;

/** @hide Package-resolved facts required to instantiate one manifest receiver. */
parcelable NativeReceiverInfo {
    NativeComponentName component;
    String packageName;
    int definingUid;
    String processName;
    int targetSdkVersion;
    @nullable String permission;
    boolean exported;
    boolean visibleToInstantApp;
    boolean instantApp;
    int priority;
    boolean persistent;
}
