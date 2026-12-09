// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

oneway interface IDataLoaderStatusListener {
    const int DATA_LOADER_DESTROYED = 0;
    const int DATA_LOADER_BINDING = 1;
    const int DATA_LOADER_BOUND = 2;
    const int DATA_LOADER_CREATED = 3;
    const int DATA_LOADER_STARTED = 4;
    const int DATA_LOADER_STOPPED = 5;
    const int DATA_LOADER_IMAGE_READY = 6;
    const int DATA_LOADER_IMAGE_NOT_READY = 7;
    const int DATA_LOADER_UNAVAILABLE = 8;
    const int DATA_LOADER_UNRECOVERABLE = 9;

    void onStatusChanged(int dataLoaderId, int status);
}
