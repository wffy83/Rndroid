// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

import com.android.server.pm.nativepackage.NativeActivityOption;

/** ResolveInfo results and the original ParceledListSlice retriever for the remaining entries. */
parcelable NativeActivityOptionsSlice {
    NativeActivityOption[] inlineOptions;
    int remaining;
    @nullable IBinder retriever;
}
