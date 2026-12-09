// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeActivityQuery;

/** Intent and its resolved MIME type for the original activity-options query. */
parcelable NativeActivityOptionIntent {
    NativeActivityQuery original;
    @nullable NativeActivityQuery selector;
    @nullable String resolvedType;
}
