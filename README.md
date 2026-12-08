# Skyward for OPPO Find X8 Ultra (PKJ110)

这是 OPPO Find X8 Ultra（`PKJ110` / `OP5DD3L1`）的第三方 Recovery 移植。已在国行 `PKJ110_15.0.1.622(CN01)` 上验证日常 Recovery 功能。完整的原厂 OTA 和救机流程仍待验收。

移植基于 Rust 编写的 Skyward v0.5.2，沿用上游的 [`GPL-3.0-or-later` 许可证](LICENSE)。上游项目为 [kirklin/skyward](https://github.com/kirklin/skyward)。

## 目前功能

| 功能 | `.622(CN01)` 实机状态 |
| --- | --- |
| Recovery 界面 | 可启动，触控、亮度调节和振动可用 |
| 内部存储 | 可用本机锁屏凭据解密，已打开文本文件并核对内容。照片和下载等共享文件从「内部存储」进入 |
| USB 文件传输 | MTP 已实测 |
| ADB sideload | 电脑可识别 sideload，退出后普通 ADB 恢复。ZIP 安装仍待验证 |
| fastbootd | 已实测进入、只读查询和返回 Recovery。返回期间缺少进度反馈 |
| 原厂 OTA | 已修正 `.622` 包的机型识别，并核对原厂 ZIP 元数据。安装确认页及实际安装仍待验收 |

Wi‑Fi、完整备份与还原、双系统和跨固件版本兼容性仍待实机验证。每次重新进入 Recovery 后，如需访问受凭据保护的数据，需要再次解锁。

## 移植方式

构建时从源码编译 Android ARM64 的 Skyward 和 `skyward-system-init`，再将程序、字体和设备配置装入 `.622` 原厂 Recovery 的 ramdisk。Recovery 镜像头为 v4，内核字段为 0。启动仍使用手机原有的内核、`vendor_boot` 和 `dtbo`。

`ports/pkj110/device.toml` 保存本机配置。`skyward-pack recovery --pkj110-ui` 校验原厂底包和设备标识，让原厂 `recovery` 服务启动 Skyward，停用 Phoenix，并在原厂 USB 配置上接入 MTP。版本及安全补丁属性沿用原厂值。当前构建以该机型、该版本的原厂镜像为准。

## 从源码构建

在 x86_64 Linux 或 WSL Ubuntu 中，进入 `skyward-pkj110` 源码根目录。准备 Rust `1.100.0` 和 `aarch64-linux-android` 目标、Android NDK r29、`cargo-ndk` 4.1.2 和 `lz4`，并设置 `ANDROID_NDK_HOME`。

```bash
bash ports/pkj110/build.sh \
  '/path/to/stock-recovery.img' \
  target/PKJ110-622-Skyward-test2.img
```

`stock-recovery.img` 取自 `PKJ110_15.0.1.622.zip`。构建脚本校验底包，产物应为 `104857600` 字节，并打印 SHA-256。已有 WSL Ubuntu 环境时，也可从源码根目录运行下面的命令。脚本会安装所需工具，并从仓库旁的 `官方相关数据/recovery.img` 读取底包。

```bash
bash ports/pkj110/build-wsl.sh target/PKJ110-622-Skyward-test2.img
```

工作区可以整目录移动。保留源码目录和同级 `官方相关数据/recovery.img` 的位置关系，进入新路径下的源码目录后运行相同的构建命令。

每次改动后用新文件名构建。同名镜像已存在时，WSL 脚本会打印它的 SHA-256 后退出。原厂底包、生成的镜像、调试日志和私用交接记录保存在本地。

| 镜像 | SHA-256 |
| --- | --- |
| `.622` 原厂 `recovery.img` | `0e7a70cc6c1c0c8ef63763a2b9efd818cb4b4258ba329503bd7d7d212ee69108` |
| 已实测的 `PKJ110-622-Skyward-haptics-test1.img` | `e0b8803ecced6303ae86e5997219e58ca40c320cfbc45d20b8429510a216ecce` |

## 原厂 OTA 的待验收项目

1. 启动测试镜像，从 Skyward 的本地安装入口选择 `PKJ110_15.0.1.622.zip`。
2. 核对确认页显示的版本和清除数据提示，然后返回。出现电量、版本或快照拦截时，记录提示并结束本轮。
3. 将实际写入、切换槽位、重启进入系统和检查数据保留情况作为独立验收。普通 `adb sideload` 可能在检查通过后直接写入，确认页测试应走本地安装。

## 救机路线图

- **优先做 fastbootd 返回反馈。** 点「进入恢复模式」后先显示「正在返回 Recovery」，给出 USB 切换和分区准备的阶段提示，并防止重复触发。第一步可先画出静态提示。持续动画需要让等待和准备工作离开界面线程，并在失败时显示卡在哪一步。
- **评估恢复被禁用或冻结的应用。** 这个入口面向能进 Recovery、却在禁用关键应用后无法启动系统的情况。先做只读诊断，核对实际工具、Android 用户和包名，区分禁用、暂停或隐藏，以及由模块在启动时重新应用的冻结。确认 Android 15 和 ColorOS 的状态来源后，再做单个应用的预览、备份和恢复，保留撤销路径。先用可正常启动的测试环境和非关键应用验证，确认重启后状态能保持，再把它用于救机。
- **补齐救机验收。** 先验证 OTA 确认页，再按单独的测试计划验证原厂全量包写入、切槽和回系统。按需验收 Wi‑Fi、备份恢复和 USB 故障提示。
