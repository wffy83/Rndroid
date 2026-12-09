// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativepackage;

/** @hide SharedLibraryInfo and its resolved dependencies from Package's provider graph. */
parcelable NativeServiceSharedLibrary {
    @nullable String path;
    @nullable String packageName;
    @nullable String[] codePaths;
    String name;
    long version;
    int libraryType;
    String declaringPackageName;
    long declaringPackageVersion;
    @nullable int[] dependencies;
    boolean nativeLibrary;
}
