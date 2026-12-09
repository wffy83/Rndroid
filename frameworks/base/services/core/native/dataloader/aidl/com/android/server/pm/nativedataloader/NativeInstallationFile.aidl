// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

// `InstallationFileLocation` is an int-backed enum on API 34.
@RustDerive(Clone=true, PartialEq=true)
parcelable InstallationFileParcel {
    String name;
    int location;
    long size;
    byte[] metadata;
    byte[] signature;
}
