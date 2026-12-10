# Rndroid

Rndroid is a Rust reimplementation of Android 14 built with AI vibe coding.

**Status: Prototype**

This release includes the source and complete image ZIPs for the x86_64 Android Emulator and Pixel 7 (`panther`). [GitHub Releases](https://github.com/wffy83/Rndroid/releases)

Both images use `userdebug` builds with SELinux permissive. Network settings, Quick Settings, and some hardware features are still in development.

## Screenshots

<p>
  <img src="docs/images/avd-app-drawer.png" width="224" alt="App drawer showing Settings and 16 ToDo test apps">
  <img src="docs/images/avd-todo-list.png" width="224" alt="ToDo MVP showing two completed sample tasks">
  <img src="docs/images/avd-display-settings.png" width="224" alt="Display settings with brightness, lock screen, and screen timeout options">
</p>

## Performance

| Metric                                      |       Rndroid | AOSP API 34 | Reduction |
| ------------------------------------------- | ------------: | ----------: | --------: |
| Time to Android's boot-complete signal      |    **10.9 s** |      16.8 s |       35% |
| Guest RAM in use                            |   **705 MiB** |   1,225 MiB |       42% |
| Guest anonymous memory                      | **188.5 MiB** |   525.9 MiB |       64% |
| `system_server` proportional set size (PSS) |  **68.3 MiB** |   193.0 MiB |       65% |
| `system_server` threads                     |        **95** |         185 |       49% |
| Launcher process start to first Home frame  |    **1.23 s** |      3.14 s |       61% |
| Launcher process PSS on Home                |  **26.3 MiB** |    49.5 MiB |       47% |
| Launcher foreground process threads         |        **22** |          32 |       31% |
| Settings launch to first frame              |    **459 ms** |      678 ms |       32% |
| Settings foreground process PSS             |  **20.2 MiB** |    46.6 MiB |       57% |
| Settings foreground process threads         |         **9** |          27 |       67% |
| ToDo MVP launch to first frame              |    **477 ms** |      580 ms |       18% |
| ToDo MVP foreground process PSS             |  **21.3 MiB** |    31.0 MiB |       31% |
| ToDo MVP foreground process threads         |        **10** |          19 |       47% |

Both images used the same Linux/KVM emulator setup (4 vCPUs, 4 GiB of RAM, 1080p SwANGLE). They run different system components and ship different Home layouts. System and Launcher figures are medians from three fresh boots per image, with memory and threads sampled 20–30 seconds after boot completion. Guest RAM in use is `MemTotal − MemAvailable`.

Settings and ToDo MVP figures are medians from five cold-process launches per app. Launch time runs from icon touch release to the first presented frame. PSS and thread counts were sampled 5–9 seconds later.

## ToDo MVP demo

ToDo MVP is a task-list sample from Google's Android Architecture Samples project. The demo compares Rndroid's Rust port with the Java version running on AOSP, using the same 1,000 tasks. [Original ToDo MVP sample](https://github.com/android/architecture-samples/blob/30f7c5a16bb0854e003530e81403e922e745d311/README.md)

## Build from source

Use an x86_64 Linux host with Git, Repo, Python 3.9 or later, and the AOSP build dependencies. From the Rndroid checkout, run the commands below. The setup tool fetches the AOSP `android-14.0.0_r1` baseline and Google's Rust 1.93.1 toolchain, then applies the Rndroid source to a separate build directory. [AOSP build requirements](https://source.android.com/docs/setup/start/requirements)

```bash
python3 tools/prepare_source.py --workspace ../rndroid-aosp
cd ../rndroid-aosp
export NATIVE_ANDROID_BUILD_MODE=release
export BUILD_BROKEN_DISABLE_BAZEL=true
source build/envsetup.sh
```

| Target | Select the product | Package the image |
| --- | --- | --- |
| x86_64 emulator | `lunch sdk_phone64_x86_64_native_todo_stress-userdebug` | `m emu_img_zip` |
| Pixel 7 | `lunch aosp_panther_native-userdebug` | `m updatepackage` |

Run the setup command again after changing the Rndroid checkout. Use `--reference` to reuse an existing AOSP checkout or mirror. For a Pixel 7 build, obtain the matching `UP1A.231005.007` stock components first. [Google Pixel 7 driver binaries](https://developers.google.com/android/drivers#panther)

## Licensing

Copyright (c) 2026 wffy@hotmail.com. Original Rndroid code owned by this copyright holder is licensed under [Apache License 2.0](LICENSE). AOSP-derived code, third-party components, and bundled assets retain their applicable licenses and notices. Pixel 7 stock components are subject to their own terms.

- The emulator image uses Android Common Kernel 6.1.23. [Kernel source](https://android.googlesource.com/kernel/common/+/7e35917775b8b3e3346a87f294e334e258bf15e6)
- The Pixel 7 boot image uses Android Common Kernel 5.10.157. [Kernel source](https://android.googlesource.com/kernel/common/+/5c7ff5dc7aace613470615ca3453d37c407a3551)
