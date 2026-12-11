# Skyward for OPPO Find X8 Ultra (PKJ110)

这是 OPPO Find X8 Ultra 国行版（`PKJ110` / `OP5DD3L1`）的第三方 Recovery，基于 [Skyward v0.5.2](https://github.com/kirklin/skyward)，使用 [GPL-3.0-or-later 许可证](LICENSE)。本项目的实机验证针对 ColorOS `PKJ110_15.0.1.622(CN01)`。

当前正式版为 **v0.1.4**，可从 [GitHub Releases](https://github.com/Cili1029/skyward-pkj110/releases) 下载镜像，并按下表核对 SHA-256。各版更新见 [v0.1.4 发行说明](docs/releases/v0.1.4.md)、[v0.1.3 发行说明](docs/releases/v0.1.3.md) 和 [v0.1.2 发行说明](docs/releases/v0.1.2.md)。

## 正式发行镜像校验

| 版本 | GitHub 发行附件 | SHA-256 |
| --- | --- | --- |
| v0.1.4 | `PKJ110-622-Skyward-v0.1.4.img` | `79f7c21fe2fd9a632ee1eb6c6b727a1adff61d7a81c33dc20bcae02ed07ac689` |
| v0.1.3 | `PKJ110-622-Skyward-v0.1.3.img` | `b817f34e70534a9bb806bb0be1236f39df8bb90edc79e22714590aee0a749d46` |
| v0.1.2 | `PKJ110-622-Skyward-v0.1.2.img` | `4fb0788cf060b68620715f4b9a1dc25dfe8a93fda65c9f074c702fdf103f5705` |
| v0.1.1 | `PKJ110-622-Skyward-v0.1.1.img` | `982d61abcfab11b13fcb96233e8c0089d03b41a955905483684a91728152d2ca` |
| v0.1.0 | `PKJ110-622-Skyward-app-thaw-write.img` | `66bc455bae08898d0bf665773e35a6f6a638a9b18bf23787f05a4381a2864d36` |

## 功能与实机验证

界面默认使用简体中文，可在「设置 → 语言」切换到繁體中文或 English。

| 功能 | 在 `.622(CN01)` 上的验证情况 |
| --- | --- |
| Recovery 界面 | 已验证启动、触控、亮度调节、振动，以及状态栏的时间、电量和电池温度。暂时读不到电量时，电池图标显示问号。 |
| 内部存储 | 已使用本机锁屏凭据解密机主存储并读取文件。每次重新进入 Recovery 后，如需访问受保护的文件，要再次解密。 |
| 文件管理与搜索 | 根目录提供带专属图标的「内部存储」入口；搜索结果可直接打开对应功能，并在需要时定位到设置项。 |
| USB 文件传输 | 已验证 Windows 与手机通过 MTP 双向复制文件。文件传输开启但机主存储尚未解密时，设置页显示「已开启，等待解密」。 |
| 应用解冻 | 已验证列表和确认页显示应用名称、图标和包名。用 Hail「Root 停用」的应用解冻后从列表消失，重启系统后可正常打开。已核对成功写入后临时备份无残留。 |
| 终端与屏幕键盘 | 已验证 TXT 导入、编辑、执行和取消。Shift 支持小写、单次大写和锁定大写，切到数字再返回仍保留大写锁定。 |
| fastbootd | 已验证进入、只读查询和返回 Recovery。返回时在原菜单上方显示转圈提示，切换期间屏蔽底层操作。 |
| ADB sideload | 已验证电脑可识别 sideload，退出后普通 ADB 连接恢复。通过 sideload 写入 ZIP 仍待验证。 |
| 原厂 OTA 与 A/B 快照 | 已验证本地 OTA 安装确认页，以及「高级 → 系统更新状态」中的快照状态。完整 OTA 写入、切槽后启动、数据保留和实际快照合并仍待验证。 |

完整备份与还原、双系统，以及其他固件版本的兼容性仍待实机验证。

## 常用操作

**解冻应用。** 在主页完成「解密」，再进入「高级 → 应用解冻」。机主存储锁定时，点击入口会提示先解密。列表保留原始包名，并按需读取当前语言的应用名称和图标。找不到 APK 时会按包名查找 ColorOS 主题图标。选择应用并滑动启用，返回列表即可查看结果。写入失败时会尝试从临时备份恢复。

**从内部存储导入终端命令。** 打开「高级 → 终端」，点右上角「导入 TXT」。选择器从内部存储顶层（`/sdcard`）打开，可进入 `Download` 等目录。支持最大 2 MiB 的 UTF-8 文本和 Windows 换行。可以在草稿中编辑命令，点「发送并执行」才会运行。返回会丢弃草稿，原文件保持原样。终端忙时会保留草稿。

**核对本地 OTA 包。** 在「安装 → 从内部存储安装」选择 `PKJ110_15.0.1.622.zip`。已验证确认页显示公开版本 `PKJ110_15.0.1.622(CN01)` 和构建号 `V.1382233_c65d20_bca618`。仅核对包信息时请使用本地安装入口，ADB sideload 在检查通过后可能直接写入。

## 从源码构建

[设备配置](ports/pkj110/device.toml) 针对 `.622` 原厂 Recovery。构建脚本编译 Android ARM64 程序，把程序、字体和设备配置装入原厂 ramdisk。生成的镜像使用 v4 镜像头，内核字段为 0，启动沿用手机原有的内核、`vendor_boot` 和 `dtbo`。

从 `PKJ110_15.0.1.622.zip` 提取原厂 `recovery.img`。该文件的 SHA-256 为 `0e7a70cc6c1c0c8ef63763a2b9efd818cb4b4258ba329503bd7d7d212ee69108`。

使用 x86_64 WSL Ubuntu 时，把底包放在仓库同级的 `官方相关文件/recovery.img`，进入源码根目录运行以下命令。脚本会准备所需工具并校验底包。

```bash
bash ports/pkj110/build-wsl.sh "target/PKJ110-622-Skyward-local-$(date +%Y%m%d-%H%M%S).img"
```

在已有工具链的 x86_64 Linux 上，准备 Rust `1.100.0`、`aarch64-linux-android` 目标、Android NDK r29、`cargo-ndk` 4.1.2 和 `lz4`，并设置 `ANDROID_NDK_HOME`。然后从源码根目录运行以下命令，将底包路径替换为实际位置。

```bash
bash ports/pkj110/build.sh /path/to/stock-recovery.img \
  "target/PKJ110-622-Skyward-local-$(date +%Y%m%d-%H%M%S).img"
```

脚本会校验输出大小为 `104857600` 字节（100 MiB），并打印 SHA-256。每次构建请使用新的输出文件名。以版本号结尾的镜像文件名会决定「设置 → 关于」中显示的移植版版本号；其余 Git 构建使用当前干净提交上的版本标签或 `dev-提交号`，有未提交改动时附加 `-dirty`。
