// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;
import com.android.server.pm.nativepackage.NativeServiceMetaData;

/** @hide Actual Package component facts consumed by system service binding. */
parcelable NativeServiceComponent {
    String packageName;
    String className;
    String processName;
    int uid;
    int targetSdkVersion;
    int flags;
    @nullable String permission;
    NativeServiceMetaData[] metadata;
}
