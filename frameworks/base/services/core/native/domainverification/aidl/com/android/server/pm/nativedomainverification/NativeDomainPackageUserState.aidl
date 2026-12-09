// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativedomainverification;

parcelable NativeDomainPackageUserState {
    int userId;
    boolean installed;
    // PackageUserStateUtils.isPackageEnabled(userState, pkg), not merely a raw enabled flag.
    boolean enabled;
    boolean suspended;
    boolean instantApp;
    // PackageUserStateInternal.getFirstInstallTimeMillis().
    long firstInstallTimeMillis;
}
