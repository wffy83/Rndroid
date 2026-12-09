// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeContentValue;

parcelable NativeContentQueryResult {
    String[] columns;
    NativeContentValue[] cells;
    int rowCount;
    long generation;
}
