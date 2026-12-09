// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.role.nativerole;

/** @hide Folded add/remove/clear request for the Native Role owner. */
parcelable NativeRoleHolderMutation {
    /** 0 add, 1 remove, 2 clear. */
    int operation;
    String roleName;
    @nullable String packageName;
    int flags;
    int userId;
}
