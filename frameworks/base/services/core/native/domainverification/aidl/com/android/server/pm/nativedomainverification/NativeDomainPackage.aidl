// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativedomainverification;

import com.android.server.pm.nativedomainverification.NativeDomainIntentFilter;
import com.android.server.pm.nativedomainverification.NativeDomainPackageUserState;

parcelable NativeDomainPackage {
    String packageName;
    // PackageStateInternal.getDomainSetId(); allocated through generateDomainSetId before scan.
    String domainSetId;
    // PackageUtils.computeSignaturesSha256Digest(signingDetails.getSignatures()).
    @nullable String signatureSha256;
    boolean systemPackage;
    // SystemConfig.getLinkedApps().contains(packageName).
    boolean linkedSystemApp;
    // Per-package PlatformCompat RESTRICT_DOMAINS (175408749) result.
    boolean restrictDomains;
    // Per-package PlatformCompat SETTINGS_API_V2 (178111421) result.
    boolean settingsApiV2;
    NativeDomainIntentFilter[] intentFilters;
    NativeDomainPackageUserState[] userStates;
    // Legacy IntentFilterVerificationInfo status, or STATUS_UNDEFINED when absent.
    int legacyVerificationStatus;
    // Legacy per-user status pairs. Duplicate IDs follow SparseIntArray.put last-value semantics.
    int[] legacyUserIds;
    int[] legacyUserStates;
}
