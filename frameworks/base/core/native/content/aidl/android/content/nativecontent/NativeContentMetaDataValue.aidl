// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

/** Typed API-34 manifest meta-data value. kind selects exactly one payload field. */
parcelable NativeContentMetaDataValue {
    int kind;
    @nullable String stringValue;
    boolean booleanValue;
    int integerValue;
    int floatBits;
    int resourceId;
}
