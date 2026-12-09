// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** Parsed PermissionInfo fields required by the current Framework declaration consumer. */
parcelable NativePackagePermissionDeclaration {
    String name;
    @nullable String group;
    int flags;
}
