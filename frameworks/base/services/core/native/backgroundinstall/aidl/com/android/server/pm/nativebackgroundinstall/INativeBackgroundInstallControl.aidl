// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativebackgroundinstall;

// The Java service returns PackageInfo objects after first asking Package for the caller-visible
// package list and then filtering it by this owner's state.  Native callers keep that division:
// this service returns the authoritative membership names, while the real Package client owns
// the caller-visible PackageInfo projection and flags.  This avoids a copied PackageInfo model
// or a second Package authority in BackgroundInstallControlService.
interface INativeBackgroundInstallControl {
    String[] getBackgroundInstalledPackageNames(long flags, int userId);
}
