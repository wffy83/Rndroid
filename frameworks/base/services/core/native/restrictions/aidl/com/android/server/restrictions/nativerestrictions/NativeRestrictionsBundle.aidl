// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

import com.android.server.restrictions.nativerestrictions.NativeRestrictionNode;

/** @hide Typed Native projection of Android's application-restrictions Bundle. */
parcelable NativeRestrictionsBundle {
    NativeRestrictionNode[] nodes;
}
