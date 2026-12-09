// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.role.nativerole;

/** @hide Oneway projection of RemoteCallback result presence. */
oneway interface INativeRoleResultCallback {
    void onResult(boolean successful);
}
