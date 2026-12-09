// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

import android.content.nativecontent.NativeContentMetaDataValue;

/** One Package-owned typed manifest meta-data entry. */
parcelable NativeContentMetaDataEntry {
    String name;
    NativeContentMetaDataValue value;
}
