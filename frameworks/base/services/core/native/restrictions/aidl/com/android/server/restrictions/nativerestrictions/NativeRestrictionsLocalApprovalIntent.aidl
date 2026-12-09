// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

import com.android.server.restrictions.nativerestrictions.NativeRestrictionsComponent;

/** @hide Explicit local-approval activity Intent returned by RestrictionsManagerService. */
parcelable NativeRestrictionsLocalApprovalIntent {
    String action;
    String packageName;
    NativeRestrictionsComponent component;
}
