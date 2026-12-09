// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

/** @hide Coarse creation input owned by the Native User authority. */
parcelable NativeUserCreateRequest {
    @nullable String name;
    String userType;
    int flags;
    int parentId;
    boolean preCreate;
    String[] disallowedPackages;
}
