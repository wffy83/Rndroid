// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

import com.android.server.restrictions.nativerestrictions.NativeOptionalString;

/**
 * @hide One pre-order node in an application-restrictions Bundle tree.
 *
 * parentIndex is -1 for a root Bundle entry.  A BUNDLE_ARRAY child is a BUNDLE node with no key.
 * This flat form preserves arbitrary nested Android Bundle values without recursive AIDL types.
 */
parcelable NativeRestrictionNode {
    @nullable String key;
    int parentIndex;
    int kind;
    boolean booleanValue;
    int integerValue;
    @nullable String stringValue;
    @nullable NativeOptionalString[] stringArrayValue;
}
