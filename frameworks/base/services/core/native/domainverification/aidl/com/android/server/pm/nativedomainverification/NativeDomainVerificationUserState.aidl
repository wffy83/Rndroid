// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativedomainverification;

parcelable NativeDomainVerificationUserState {
    String domainSetId;
    String packageName;
    int userId;
    boolean linkHandlingAllowed;
    String[] hosts;
    int[] states;
}
