// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeContentNamedValue;

parcelable NativeContentCallResult {
    /** Distinguishes a null result Bundle from a present, possibly empty Bundle. */
    boolean hasValues;
    NativeContentNamedValue[] values;
    long generation;
}
