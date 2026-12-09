// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide Component classes queried by the Native RoleController. */
@Backing(type="int")
enum RoleComponentKind {
    ACTIVITY = 0,
    BROADCAST_RECEIVER = 1,
    SERVICE = 2,
    CONTENT_PROVIDER = 3,
}
