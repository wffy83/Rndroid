// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativedomainverification;

parcelable NativeDomainIntentFilter {
    // IntentFilter.getAutoVerify().
    boolean autoVerify;
    // IntentFilter.hasCategory(Intent.CATEGORY_DEFAULT).
    boolean hasDefaultCategory;
    // IntentFilter.handlesWebUris(false).
    boolean handlesWebUris;
    // IntentFilter.handlesWebUris(true).
    boolean handlesAutoVerifyWebUris;
    // IntentFilter data-authority host values in parsed-package traversal order.
    String[] hosts;
}
