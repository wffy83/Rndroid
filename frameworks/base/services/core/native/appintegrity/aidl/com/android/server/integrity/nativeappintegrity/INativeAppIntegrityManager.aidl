// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.integrity.nativeappintegrity;

import com.android.server.integrity.nativeappintegrity.INativeAppIntegrityStatusCallback;
import com.android.server.integrity.nativeappintegrity.INativeAppIntegrityVerificationCallback;
import com.android.server.integrity.nativeappintegrity.NativeIntegrityInstallRequest;
import com.android.server.integrity.nativeappintegrity.NativeIntegrityRule;
import com.android.server.integrity.nativeappintegrity.NativeIntegrityRuleSet;

interface INativeAppIntegrityManager {
    void updateRuleSet(in NativeIntegrityRuleSet ruleSet,
            in INativeAppIntegrityStatusCallback statusCallback);
    String getCurrentRuleSetVersion();
    String getCurrentRuleSetProvider();
    NativeIntegrityRule[] getCurrentRules();
    String[] getWhitelistedRuleProviders();

    // Explicit Binder transport only. The in-system native PackageInstaller owner receives the
    // composition's NativeAppIntegrityPackageInstallerAdapter directly; neither side discovers
    // this service through a global registry. The service posts evaluation to its API-34
    // AppIntegrityManagerServiceHandler and reports completion through this owner-specific
    // callback; it does not create a verifier broadcast or replacement executor.
    void verifyInstall(in NativeIntegrityInstallRequest request,
            in INativeAppIntegrityVerificationCallback verificationCallback);
}
