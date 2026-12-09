// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.permissioncontroller.role.nativerolecontroller;

/** @hide One-shot equivalent of RemoteCallback's Bundle.EMPTY/null Role result. */
oneway interface INativeRoleControllerCallback {
    void onResult(boolean successful);
}
