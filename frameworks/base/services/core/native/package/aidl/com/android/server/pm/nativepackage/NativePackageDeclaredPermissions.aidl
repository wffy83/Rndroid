// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativePackagePermissionDeclaration;

/** Present PackageInfo projection; a null declaration array is distinct from a missing package. */
parcelable NativePackageDeclaredPermissions {
    @nullable NativePackagePermissionDeclaration[] permissions;
    @nullable String[] requestedPermissions;
}
