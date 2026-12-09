// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.RoleComponentKind;

/** @hide One RoleController intent-component query executed by the Package owner. */
parcelable RoleComponentQuery {
    RoleComponentKind kind = RoleComponentKind.ACTIVITY;
    String action;
    String[] categories;
    @nullable String dataScheme;
    @nullable String dataType;
    @nullable String packageName;
    int flags;
    int userId;
}
