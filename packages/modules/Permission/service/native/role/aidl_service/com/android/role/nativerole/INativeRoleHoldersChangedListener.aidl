// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.role.nativerole;

/** @hide Holder-change callback delivered by Permission's process-shared ForegroundThread. */
oneway interface INativeRoleHoldersChangedListener {
    void onRoleHoldersChanged(String roleName, int userId);
}
