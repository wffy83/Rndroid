// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

/** @hide Immutable User owner snapshot; not a UserInfo compatibility parcelable. */
parcelable NativeUserRecord {
    int id;
    int serialNumber;
    @nullable String name;
    int flags;
    String userType;
    long creationTimeMillis;
    long lastLoggedInTimeMillis;
    long lastEnteredForegroundTimeMillis;
    int profileGroupId;
    int profileBadge;
    int restrictedProfileParentId;
    boolean partial;
    boolean preCreated;
    boolean guestToRemove;
}
