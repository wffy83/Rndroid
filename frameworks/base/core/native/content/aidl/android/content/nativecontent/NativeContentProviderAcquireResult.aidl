// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeAcquiredProvider;
import android.content.nativecontent.NativeContentProviderNotFound;
import android.content.nativecontent.NativeLocalAcquiredProvider;

/** Closed acquisition sum: malformed nullable remote/local combinations are unrepresentable. */
union NativeContentProviderAcquireResult {
    NativeContentProviderNotFound notFound;
    NativeAcquiredProvider remote;
    NativeLocalAcquiredProvider local;
}
