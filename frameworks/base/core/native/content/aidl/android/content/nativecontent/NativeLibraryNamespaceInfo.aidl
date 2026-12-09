// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

/** @hide Same-generation Package/ABI native-library facts, with no classpath/loader data. */
parcelable NativeLibraryNamespaceInfo {
    int targetSdkVersion;
    boolean systemApp;
    boolean updatedSystemApp;
    boolean vendor;
    boolean product;
    String[] librarySearchPaths;
    String dataDir;
    String[] nativeSharedLibraries;
}
