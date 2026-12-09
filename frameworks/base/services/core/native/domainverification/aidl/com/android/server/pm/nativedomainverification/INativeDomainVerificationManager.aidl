// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativedomainverification;

import com.android.server.pm.nativedomainverification.NativeDomainCandidate;
import com.android.server.pm.nativedomainverification.NativeDomainOwner;
import com.android.server.pm.nativedomainverification.NativeDomainPackage;
import com.android.server.pm.nativedomainverification.NativeDomainVerificationInfo;
import com.android.server.pm.nativedomainverification.NativeDomainVerificationUserState;
import com.android.server.pm.nativedomainverification.NativeShellResult;

interface INativeDomainVerificationManager {
    String[] queryValidVerificationPackageNames();
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    @nullable NativeDomainVerificationInfo getDomainVerificationInfo(String packageName);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    int setDomainVerificationStatus(String domainSetId, in String[] domains, int state);
    void setDomainVerificationLinkHandlingAllowed(String packageName, boolean allowed, int userId);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    int setDomainVerificationUserSelection(String domainSetId, in String[] domains,
            boolean enabled, int userId);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    @nullable NativeDomainVerificationUserState getDomainVerificationUserState(
            String packageName, int userId);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    NativeDomainOwner[] getOwnersForDomain(String domain, int userId);
    boolean setLegacyUserState(String packageName, int userId, int state);
    int getLegacyUserState(String packageName, int userId);

    String generateDomainSetId();
    void onPackageAdded(in NativeDomainPackage packageState);
    void onPackageUpdated(in NativeDomainPackage packageState);
    void onPackageRemoved(String packageName);
    void onPackageDataCleared(String packageName, int userId);
    void onUserCreated(int userId);
    void onUserRemoved(int userId);
    void onBootPhase(int phase);
    void onUserUnlocked(int userId);
    // Package calls this whenever its effective DomainVerificationProxy is replaced, including
    // replacement with the unavailable proxy. It invalidates V1 callback tokens from the old one.
    void onVerifierChanged();
    void verifyPackages(in @nullable String[] packageNames, boolean reVerify);
    void reportLegacyVerification(int verificationId, int verificationCode,
            in @nullable String[] failedDomains);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    int approvalLevelForDomain(String packageName, String host, int userId,
            boolean includeNegative);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    NativeDomainCandidate[] filterToApprovedCandidates(String host,
            in NativeDomainCandidate[] candidates, int userId);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    NativeShellResult executeShell(String command, in String[] arguments);
    byte[] backupState(int userId);
    // @framework_binder_dispatch com.android.server.pm.verify.domain.DomainVerificationManagerStub
    void restoreState(in byte[] state, int userId);
}
