// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeActivityInfo;

/** Selected ResolveInfo and its original position in the supplied specific Intent array. */
parcelable NativeActivityOption {
    NativeActivityInfo activity;
    int labelResourceId;
    @nullable char[] nonLocalizedLabel;
    int iconResourceId;
    int roundIconResourceId;
    int specificIndex = -1;
}
