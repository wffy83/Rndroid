// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide One Package-computed SHA-256 signing-certificate digest for runtime-permission backup. */
parcelable RuntimePermissionBackupSigningDigest {
    byte[] sha256;
}
