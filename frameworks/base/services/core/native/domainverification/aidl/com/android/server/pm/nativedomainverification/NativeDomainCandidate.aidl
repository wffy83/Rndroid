// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativedomainverification;

parcelable NativeDomainCandidate {
    String packageName;
    String componentName;
    // Index in AndroidPackage.getActivities(), not resolver ranking. It drives AOSP's
    // filterToLastDeclared tie-breaker after approved-package filtering.
    int declarationOrder;
    boolean autoResolutionAllowed;
}
