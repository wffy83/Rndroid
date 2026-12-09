// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

// `DataLoaderType` is an int-backed enum on API 34, so its parcel representation is this int.
@RustDerive(Clone=true, PartialEq=true)
parcelable DataLoaderParamsParcel {
    int type;
    String packageName;
    String className;
    String arguments;
}
