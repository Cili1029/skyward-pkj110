# Skyward for OPPO Find X8 Ultra (PKJ110)

这是 OPPO Find X8 Ultra（`PKJ110` / `OP5DD3L1`）的第三方 Recovery 移植。已在国行 `PKJ110_15.0.1.622(CN01)` 上验证日常 Recovery 功能。完整的原厂 OTA 和救机流程仍待验收。

移植基于 Rust 编写的 Skyward v0.5.2，沿用上游的 [`GPL-3.0-or-later` 许可证](LICENSE)。上游项目为 [kirklin/skyward](https://github.com/kirklin/skyward)。

`v0.1.3` 正式镜像基于已通过实机验收的 `rc.13` 源码构建。[v0.1.3 发行说明与镜像校验](docs/releases/v0.1.3.md) · [上一版 v0.1.2](docs/releases/v0.1.2.md)

## 目前功能

界面只提供简体中文、繁體中文和 English。首次启动默认使用简体中文，可在「设置 → 语言」中切换。

| 功能 | `.622(CN01)` 实机状态 |
| --- | --- |
| Recovery 界面 | 可启动，触控、亮度调节和振动可用 |
| 内部存储 | 可用本机锁屏凭据解密，已打开文本文件并核对内容。输错锁屏凭据时的简体中文提示已实测。照片和下载等共享文件从「内部存储」进入 |
| USB 文件传输 | 已实测通过 Windows 资源管理器双向复制文件 |
| ADB sideload | 电脑可识别 sideload，退出后普通 ADB 恢复。ZIP 安装仍待验证 |
| fastbootd | 已实测进入、只读查询和返回 Recovery。进入 Fastboot 时「重启到系统」和返回 Recovery 后首页搜索框的浅蓝色高亮均已修复并实测 |
| 应用解冻 | 已实测恢复 Hail「Root 停用」的应用，重启系统后可正常打开。已核对临时备份无残留。列表显示应用图标、中文名和原始包名，`v0.1.2-rc.7` 实测通过 |
| 原厂 OTA | `.622` 本地安装确认页已通过实测。完整安装仍待验收 |
| 系统更新状态 | `v0.1.2-rc.1` 已实测可查看 A/B 快照状态。实际合并待单独验收 |

`v0.1.2-rc.1` 实机确认「关于」显示候选版本号，设置中没有在线更新入口。MTP 双向传输、sideload 进入和退出均复测通过。

`v0.1.2-rc.2` 的文件传输提示和终端 TXT 导入已在 `.622(CN01)` 上通过实机验收。

- 文件传输已开启、机主的内部存储仍待解密时，「设置 → 文件传输」显示「已开启，等待解密」。解密后，电脑可以看到内部存储。
- 在电脑上将 UTF-8 编码的 `.txt` 文件复制到内部存储，然后点手机「高级 → 终端」右上角的「导入 TXT」。选择器每次从内部存储顶层（`/sdcard`）打开，也可进入 `Download` 等子目录。支持最大 2 MiB 的文件和 Windows 换行。
- 选中文件后可以在草稿中增删、修改命令。点返回即丢弃，点「发送并执行」才会在当前终端运行，原 TXT 保持原样。如果终端正忙，草稿会保留，等提示符回来后再点一次发送。

`v0.1.2-rc.3` 的屏幕键盘已在 `.622(CN01)` 上通过实机验收。空心 Shift 箭头表示小写。点一次变为实心箭头，下一个字母大写后自动回到小写。输入字母前再点一次可锁定大写，箭头下方会出现横线。切到数字或符号再返回仍保持锁定，再点一次 Shift 回到小写。实心箭头中间的漏白已修复。

`v0.1.2-rc.4` 起「高级 → 应用解冻」列出应用图标、中文名和原始包名。名称和图标都从手机上已安装的 APK 按需读取：解析 `AndroidManifest.xml` 里的显示名和图标，按语言分包取中文名，图标是 WebP 时转成位图，都读不到时回退 ColorOS 自带的图标。`v0.1.2-rc.7` 实机通过，并确认同一次 Recovery 会话内重进列表、点开确认页再返回都不会重新读取，第二次及以后立即显示。APEX 内或没有显示名的系统组件只显示包名。

`v0.1.2-rc.5` 起从 fastbootd 返回 Recovery 不再切换成状态页：原菜单留在屏幕上，状态栏下方浮出转圈提示，先显示「正在切换 USB 模式」再显示「正在准备分区」，转圈期间底层菜单不接受点击。返回所需的 USB 切换和分区准备改在后台线程执行，界面持续刷新。

`v0.1.2-rc.6` 查明状态栏没有电量的原因：本机电量计经 ADSP 报告，而内核在固件分区挂载前会自动拉起 ADSP，失败后不再重试，电量计因此一直没有初始化。`v0.1.2-rc.7` 在挂完 `modem` 固件后重新请求 ADSP 启动，实机恢复百分比、充电状态和电池温度；读不到电量时显示带问号的电池，不再把整块电池隐藏。

`v0.1.2-rc.11` 起「高级 → 应用解冻」只在内部存储已解密后进入：未解密时点它会提示先完成「解密」，页面里不再提供解密入口。解冻列表要读的是已安装系统自己的包状态，未解密时读不到，从这个页面跳去解密再回来也容易停在旧状态。

本移植版已移除 Recovery 内的 Wi‑Fi、系统在线更新和 Skyward 自更新。「高级 → 系统更新状态」显示本机系统版本和 A/B 快照状态，并在有待合并快照时提供合并操作。完整备份与还原、双系统和跨固件版本兼容性仍待实机验证。每次重新进入 Recovery 后，如需访问受凭据保护的数据，需要再次解锁。

## 移植方式

构建时从源码编译 Android ARM64 的 Skyward 和 `skyward-system-init`，再将程序、字体和设备配置装入 `.622` 原厂 Recovery 的 ramdisk。Recovery 镜像头为 v4，内核字段为 0。启动仍使用手机原有的内核、`vendor_boot` 和 `dtbo`。

`ports/pkj110/device.toml` 保存本机配置。`skyward-pack recovery --pkj110-ui` 校验原厂底包和设备标识，让原厂 `recovery` 服务启动 Skyward，停用 Phoenix，并在原厂 USB 配置上接入 MTP。版本及安全补丁属性沿用原厂值。当前构建以该机型、该版本的原厂镜像为准。

## 从源码构建

在 x86_64 Linux 或 WSL Ubuntu 中，进入 `skyward-pkj110` 源码根目录。准备 Rust `1.100.0` 和 `aarch64-linux-android` 目标、Android NDK r29、`cargo-ndk` 4.1.2 和 `lz4`，并设置 `ANDROID_NDK_HOME`。

```bash
bash ports/pkj110/build.sh \
  '/path/to/stock-recovery.img' \
  "target/PKJ110-622-Skyward-local-$(date +%Y%m%d-%H%M%S).img"
```

`stock-recovery.img` 取自 `PKJ110_15.0.1.622.zip`。构建脚本校验底包，产物应为 `104857600` 字节，并打印 SHA-256。已有 WSL Ubuntu 环境时，也可从源码根目录运行下面的命令。脚本会安装所需工具，并从仓库旁的 `官方相关文件/recovery.img` 读取底包。

```bash
bash ports/pkj110/build-wsl.sh "target/PKJ110-622-Skyward-local-$(date +%Y%m%d-%H%M%S).img"
```

工作区可以整目录移动。保留源码目录和同级 `官方相关文件/recovery.img` 的位置关系，进入新路径下的源码目录后运行相同的构建命令。

每次改动后用新文件名构建。同名镜像已存在时，WSL 脚本会打印已有文件的 SHA-256，并以非零状态退出。原厂底包、生成的镜像、调试日志和私用交接记录保存在本地。

打包时从输出文件名末尾读取移植版版本号。例如，`bash ports/pkj110/build-wsl.sh target/PKJ110-622-Skyward-v0.1.2.img` 会在「设置 → 关于」显示 `PKJ110 移植版 v0.1.2`，同时列出上游 Skyward 版本。测试包可以使用 `v0.1.2-rc.1.img` 后缀。文件名没有版本号时，脚本优先使用当前干净提交上的本地版本标签，其余 Git 构建显示 `dev-提交号`，有未提交改动时附加 `-dirty`。

| 镜像 | SHA-256 |
| --- | --- |
| 正式版 `PKJ110-622-Skyward-v0.1.3.img` | `b817f34e70534a9bb806bb0be1236f39df8bb90edc79e22714590aee0a749d46` |
| 已发布的 `PKJ110-622-Skyward-v0.1.2.img`（Git 标签 `v0.1.2`） | `4fb0788cf060b68620715f4b9a1dc25dfe8a93fda65c9f074c702fdf103f5705` |
| 已通过实机验收的 `PKJ110-622-Skyward-v0.1.2-rc.13.img`（候选版历史校验值） | `544a419b96db8199daf4cc4009cd8313059269a30386986084d5a38c13b27094` |
| `PKJ110-622-Skyward-v0.1.2-rc.12.img`（清理解冻页旧的锁定等待逻辑） | `0a96965a90263b0a6a349a6ea73ac6a3f9f6aeee4337a627bef35cdc1dd62771` |
| `PKJ110-622-Skyward-v0.1.2-rc.11.img` | `dbb687cc7e4013fecd442e7efa7eb27798462e7fe57fb69d9cc01188da5982ab` |
| `PKJ110-622-Skyward-v0.1.2-rc.10.img` | `f415928257a67f6833f613b3d6e7fdd4341cc21bf44116645701209f42f7679d` |
| `PKJ110-622-Skyward-v0.1.2-rc.9.img` | `3cf1bec914376dbe6aaf445842a2d904468f38bc79322702cbba40591eb53f12` |
| `PKJ110-622-Skyward-v0.1.2-rc.8.img`（`rc.7` 加确认页标题修正） | `ad051240d215f9d59bf4c9b6ba66ab307a81a6d64ef64607daa8d9a9ee29f04e` |
| 已实测电量、电池温度、应用图标与中文名的 `PKJ110-622-Skyward-v0.1.2-rc.7.img` | `982551d61b02e54f6b0b9412b7f1953c9a05e528f027c76f3f9cb301e17af963` |
| `PKJ110-622-Skyward-v0.1.2-rc.6.img` | `43fc3977031b40967803841a09a719d1c0d6c528b5570207fd414dee1bed8d3e` |
| `PKJ110-622-Skyward-v0.1.2-rc.5.img` | `32c8e8e6dd162f78b8e556e86afbe1d6f8eda9e75d44054489699365d16c6633` |
| `PKJ110-622-Skyward-v0.1.2-rc.4.img` | `6ff733b4f590b58f4253097373794927f07f6fe129b72d9e5e082a5a4d960608` |
| 已实测三态 Shift 键的 `PKJ110-622-Skyward-v0.1.2-rc.3.img` | `4fb0788cf060b68620715f4b9a1dc25dfe8a93fda65c9f074c702fdf103f5705` |
| 已实测 MTP 等待解密和终端 TXT 导入的 `PKJ110-622-Skyward-v0.1.2-rc.2.img` | `2ca8b766f7b34bdb132da5d763d023963523fbf1480af9a77f2562ec24fdfbf6` |
| 已通过实机回归的 `PKJ110-622-Skyward-v0.1.2-rc.1.img` | `c61f0270c775c97e43d54c111c9c87d4fbf6dd96f9d3196a995b039683ce1780` |
| `.622` 原厂 `recovery.img` | `0e7a70cc6c1c0c8ef63763a2b9efd818cb4b4258ba329503bd7d7d212ee69108` |
| 已实测的 `PKJ110-622-Skyward-app-thaw-auto-rollback-test1.img` | `982d61abcfab11b13fcb96233e8c0089d03b41a955905483684a91728152d2ca` |
| 已实测的 `PKJ110-622-Skyward-decrypt-feedback-test1.img` | `d5a89beab4aea131a54f492045eec0295a587bb0075f5a61e8eda552eb2620ad` |
| 已实测的 `PKJ110-622-Skyward-haptics-test1.img` | `e0b8803ecced6303ae86e5997219e58ca40c320cfbc45d20b8429510a216ecce` |

## 原厂 OTA 验收

在「安装 → 从内部存储安装」选择 `PKJ110_15.0.1.622.zip`。`v0.1.2-rc.1` 实机确认该页显示包内公开版本 `PKJ110_15.0.1.622(CN01)`，下方列出构建号 `V.1382233_c65d20_bca618`。缺少公开版本时显示构建号。该包的元数据未要求清除数据。

实际写入、切换槽位、重启进入系统和检查数据保留情况待单独验收。普通 `adb sideload` 可能在检查通过后直接写入，复测确认页请走本地安装。

## 救机路线图

- **补齐救机验收。** 按单独的测试计划验证原厂全量包写入、切槽和回系统。按需验收备份恢复和 USB 故障提示。
- **恢复被禁用的应用。** `.622` 已实机验证可恢复 Hail「Root 停用」的应用。解锁内部存储后，在「高级 → 应用解冻」选择一个包名并滑动启用。解冻前保存临时备份，写入失败时自动尝试恢复，写入或恢复校验通过后删除备份。终端命令 `/system/bin/skyward app-thaw [包名]` 可用于只读诊断。
