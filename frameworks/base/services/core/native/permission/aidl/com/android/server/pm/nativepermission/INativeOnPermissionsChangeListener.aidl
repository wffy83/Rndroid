// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepermission;

/** Owner-specific Native Framework permission change callback. @hide */
oneway interface INativeOnPermissionsChangeListener {
    void onPermissionsChanged(int uid);
}
