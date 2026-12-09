// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.RoleBooleanMetaData;

/** @hide Package-owned ResolveInfo facts consumed by Native RoleController qualification. */
parcelable RoleComponentSnapshot {
    String packageName;
    String className;
    int uid;
    int targetSdkVersion;
    int componentFlags;
    @nullable String permission;
    RoleBooleanMetaData[] booleanMetaData;
    boolean exported;
    boolean directBootAware;
    int priority;
    boolean handlesAllWebData;
}
