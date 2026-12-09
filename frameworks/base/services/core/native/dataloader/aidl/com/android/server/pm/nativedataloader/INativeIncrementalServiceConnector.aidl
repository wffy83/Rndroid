// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.os.incremental;

// IncrementalService-owned control edge consumed by an incremental DataLoaderService.
interface IIncrementalServiceConnector {
    int setStorageParams(boolean enableReadLogs);
}
