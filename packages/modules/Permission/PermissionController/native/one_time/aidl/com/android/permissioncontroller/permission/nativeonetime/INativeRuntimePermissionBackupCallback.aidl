// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.permissioncontroller.permission.nativeonetime;

/** Completion of one user-scoped staged runtime-permission restore. @hide */
oneway interface INativeRuntimePermissionBackupCallback {
    /** True iff the PermissionController delayed file still contains at least one package. */
    void onComplete(boolean hasMoreBackup);
}
