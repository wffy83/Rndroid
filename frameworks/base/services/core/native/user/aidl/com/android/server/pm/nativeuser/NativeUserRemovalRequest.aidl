// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

/**
 * @hide Coarse removal input.
 *
 * currentUserId/targetUserId are retained for the development ABI but are not trusted by User;
 * the authority atomically re-reads both values from ActivityManagerInternal before mutation.
 */
parcelable NativeUserRemovalRequest {
    int userId;
    int currentUserId;
    int targetUserId;
    boolean removeWhenPossible;
    boolean overrideDevicePolicy;
}
