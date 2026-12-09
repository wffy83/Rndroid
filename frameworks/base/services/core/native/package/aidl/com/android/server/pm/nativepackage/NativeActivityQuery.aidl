// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** The fields of one Intent used by Computer activity resolution. */
parcelable NativeActivityQuery {
    @nullable String action;
    String[] categories;
    @nullable String dataUri;
    @nullable String packageName;
    @nullable String componentPackage;
    @nullable String componentClass;
    int intentFlags;
}
