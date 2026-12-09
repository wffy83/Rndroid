// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;

/** @hide Internal system-server lifecycle event routed to DevicePolicy. */
parcelable NativeDevicePolicyLifecycle {
    int kind;
    int userId;
    @nullable String packageName;
    @nullable NativeDevicePolicyComponent admin;
    /** Raw RoleManager role name, used only when kind is the DevicePolicy role-change event. */
    @nullable String roleName;
}
