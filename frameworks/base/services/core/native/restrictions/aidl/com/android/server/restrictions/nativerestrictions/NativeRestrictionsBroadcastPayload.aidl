// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

import com.android.server.restrictions.nativerestrictions.NativePersistableBundle;

/**
 * @hide Owner-specific extras transported beside the structural broadcast Intent.
 *
 * This parcelable is marshalled only for the immediate ActivityManager -> app-process delivery;
 * it is not persisted and is not a stable Native ABI.
 */
parcelable NativeRestrictionsBroadcastPayload {
    int kind;
    @nullable String packageName;
    @nullable String requestType;
    @nullable String requestId;
    NativePersistableBundle bundle;
}
