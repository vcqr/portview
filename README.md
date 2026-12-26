# PortView（GPUI 原生复刻版）

在纯 Rust + GPUI（[`gpui-kit 1.1.0`](https://github.com/longbridge/gpui-kit) / 官方 [`gpui 0.3.0`](https://github.com/zed-industries/gpui)）下对原版 [PortView 0.0.7](https://github.com/vcqr/portview)（Tauri 2 + Vue 3）进行的**高保真完全复刻**。不使用 WebView、不内嵌前端页面、不走 IPC 或 base64 图标传输，但后端规则、持久化格式、交互状态机和视觉令牌均对齐原版源码。

- 版本：`0.0.7`（与原仓库 `package.json` / `tauri.conf.json` / `src-tauri/Cargo.toml` 一致）
- 作者 / 许可：vcyang / MIT（见 `LICENSE`）
- Bundle 标识：`com.vcyang.portview`，可执行文件名：`portview`

## 功能清单（与原版代码逐项对齐）

- **连接枚举**：基于 `netstat2 0.11`（IPv4/IPv6、TCP/UDP）+ `sysinfo 0.40` 进程表。
  - TCP 状态完整映射（`SYN_RECV`、`FIN_WAIT1` 等 13 种状态字符串与原版完全一致）。
  - UDP 行固定 `remote_addr="*"`、`remote_port=0`、`state="UNCONN"`。
  - 只取 `associated_pids.first()`；PID 在进程表中找不到时进程名显示红色 `[KERNEL]` 胶囊、`start_time=0`；无 PID 时显示 `-`。
  - 进程图标按唯一 `exe_path` 去重提取，走内存正/负缓存 + `~/.portview/<md5(exe_path)>.png` 磁盘缓存。
- **筛选与搜索**：协议分段按钮（全部/TCP/UDP）、12 项状态下拉、进程名大小写不敏感子串（去首尾空格）、本地端口**十进制字符串前缀**匹配。本地立即生效，同时协议/状态变化立即重拉后端、文本输入 **300ms 防抖**重拉后端。
- **差分高亮与 5 秒删除暂存**：
  - 差分基线为上一轮**筛选后视图 `lastView`**；仅比较 `state` 标 `hasChanged`，新 id 标 `isNew`（均下一轮刷新即复位）。
  - 消失连接进入独立暂存区**按各自消失时间保留满 5 秒**（跨多轮自动刷新仍存在），支持 5100ms 兜底定时器在关闭自动刷新时也按时移除，重现或超时自动清理。
  - 首次加载或筛选变化时清空标记并清空删除暂存区。
  - CSS 优先级层叠：`new`（绿底绿左条）→ `changed`（黄底黄左条）→ `deleted`（红底红左条 + 删除线 + 次文字色）→ `selected-row`（蓝底蓝左条覆盖底色，但保留删除线）→ 调用链 `lineage-highlight`（2px 内缩 accent 虚线框 + 蓝底蓝左条，按 PID 命中多行）。
- **排序与列宽**：初始不排序；点击表头新列升序、同列在升/降间切换（无第三态）；平局使用持久随机种子（降序时种子顺序也反转）；列宽右缘 10px 拖拽（最小 50px，仅内存不持久化），默认列宽 `200/100/80/150/100/150/100/120/180`。
- **自动刷新**：默认关闭、默认 1 秒，可选 `1/2/3/5/10` 秒，关闭自动刷新时禁用间隔下拉；固定周期 `setInterval` 等价语义 + `isLoading` 防重入跳过；开启瞬间不多拉一次；状态栏仅在自动刷新开启时显示间隔项。状态变化仅打印日志，不弹通知；连接列表连续拉取失败只在第一次弹 `MessageBox`。
- **追踪（Trace）**：工具栏“追踪”输入框（等宽 84px，Enter 或按钮提交；空输入不动作且保留文本，非空立即清空输入框）——纯数字校验 → **先按本地端口实时查询**（`u16` 范围内；优先选 `LISTEN` 属主 PID，其次第一个带真值 PID 的绑定；多 PID 共享端口弹 info Toast 提示）→ **无端口绑定再按 PID 预检**并打开详情（失败弹 `traceNotFound`，保留原输入前导零文本）。
- **右侧非模态进程详情抽屉 + 调用链（Lineage）**：
  - 悬在表格右侧（`main-row` 内 `absolute` 浮层），**不挤压表格宽度、不遮挡顶部工具栏和底部状态栏**，无遮罩、点外部不关闭。
  - 左缘拖拽调宽 `[320, max(320, 80%视口宽)]` 并持久化 `drawerWidth`（默认 400）；挂载时仅对超出上限做收敛。
  - 2×2 指标卡（内存 B/KB/MB/GB 固定两位小数、CPU 一位小数百分比、启动时间、父 PID）、命令行与执行路径（max-height 96px 等宽内滚）。
  - 打开时拉取详情与调用链，详情每 1s 轮询、调用链不随秒级轮询自动刷新（手动“重新追踪”刷新）；详情轮询/手动刷新失败视为进程退出：显示黄色 `processGone` 横幅、停止轮询、保留最后成功快照（手动刷新恢复成功可清横幅但不重启轮询）。
  - 调用链：沿 PPID 追溯到根（防环 `seen`、父进程消失断链 `parent_exited`、父进程启动晚于子进程的 PID 回收防护），`root → target` 时间线（根圆点/目标光晕圆点、断链虚线与警告条、系统根标签、已定位虚线框与标签、用户名）；直接子进程按 PID 升序最多前 50 个、可折叠（默认展开，切换 PID 重置展开）。
  - 单击/聚焦 Enter 链节点或子进程 → 在表格定位第一行并平滑滚动居中（再次点击取消高亮；无匹配连接行弹 `noConnectionsForPid` info Toast 且保留高亮/已定位徽章）；双击 → 进程内下钻查看该进程（历史栈上限 20），头部“返回”逐级弹出返回；`Esc` 关闭抽屉（下拉打开时 Esc 被下拉捕获并阻止传播，只关下拉不关抽屉）。
  - 头部图标优先取调用链当前目标节点图标；加载占位文案与原组件一致复用“正在追踪调用链...”。
  - 复制（命令行 / 路径 / 调用链 `name (pid) → name (pid)`）：按钮变绿 `Check` 1.5 秒（共享一个可重置的 timer），**不弹 Toast**；抽屉内打开所在目录失败只打日志。
- **右键菜单与杀进程**：自定义三项菜单（进程详情、打开程序所在目录、杀死进程），无分隔线；无真值 PID 的“进程详情/杀死进程”项**外观不禁用但点击无反应**，“打开目录”项按 PID 真值显示/隐藏；左键点行才产生 `selected-row`，右键不改变左键选中；菜单坐标按原版 `150×60` 估算防越界。杀进程**无确认弹窗**：`kill -TERM` 失败再 `kill -KILL`（Windows 为 `TerminateProcess`），成功后先重载连接再弹成功 Toast（被杀行随后作为删除行红字删除线展示 5 秒）。
- **状态栏与系统网速**：9 项基于未筛选原始快照的彩色统计（`other` 包含 UDP `UNCONN` 等所有未单列状态，`kernel` 统计名称含 `[KERNEL]`）；独立 1s 网速采样（与连接自动刷新完全解耦），排除回环/虚拟网卡但保留 VPN 隧道，速率间隔 `<0.05s` 防抖动；`show_net` 关闭时停止轮询并隐藏网速项。
- **托盘与窗口生命周期**：
  - 中文固定文案菜单（不随界面语言切换）：显示 PortView / 显示网络流量(Check) / 关闭窗口即退出(Check) / 开机自启(Check) / 分隔线 / 退出；左键单击不弹菜单（左键抬起与双击唤起窗口），右键弹菜单。
  - 默认关窗隐藏到托盘（应用与定时器继续运行）；开启“关闭窗口即退出”后关窗直接退出；“退出”菜单项始终直接退出（绕过拦截）。
  - 托盘唤起执行 `show + unminimize + set_focus`（macOS 同时 unhide/activate 应用，不会只 `makeKeyAndOrderFront` 而漏掉 unhide）。
  - 开机自启使用 `auto-launch 0.6`（macOS `LaunchAgent`，名称 `portview`，与原版自启项共享 plist / Run 键 / desktop 文件）。
  - **单实例与二次启动激活**：跨平台单实例锁（Unix `flock` + 先建目录修复首启失效，Windows 命名互斥体）；第二次启动通过本机回环 IPC 通知首实例 `show + unminimize + focus` 后自身退出。
- **多语言与主题**：
  - `zh` / `en` 双语，**默认固定中文 `zh`**（与原版源码一致，不自动探测系统语言；fallback 为 `zh`）。文案 110 个键由脚本从原版 JSON 直接生成，不手工誊抄。
  - 浅/深两套精确色板来自 `tokens.css`；主题按钮为 28×28 `Sun`/`Moon` 图标按钮（深色显示 Sun、浅色显示 Moon，title 为目标动作）。
  - 自定义下拉（状态/间隔/语言）：固定浮层防裁剪、右缘 8px 防溢出、上下键首尾循环、Enter 选中、Esc 捕获拦截且只关下拉、点外部/窗口缩放/外部滚动关闭、重选同值不触发回调。

## 数据、持久化与缓存兼容

| 位置 | 格式与规则 |
|---|---|
| `~/.portview/settings.json` | 与原版完全互通的 JSON：`close_to_quit`（默认 `false`）、`show_net`（默认 `true`）；字段级默认值，损坏文件回落默认；切换单项时读改写并美化输出（与原一致：保存时丢弃未知字段）。 |
| `~/.portview/<md5(exe_path)>.png` | 与原版相同的键和磁盘字节（macOS `sips -s format png <icns> -o <tmp>` **不缩放后回写**，不会把共享缓存降级成小图）。内存读取按魔数嗅探：PNG 原样解码，SVG（Linux 可能写入 `.png` 后缀）用 `resvg` 全彩光栅化后显示，不会解码失败或污染缓存。 |
| `~/.portview/local-storage.json` | GPUI 无 WebView `localStorage`，用字符串键值 JSON 原样镜像原版的三个 key：`locale`（默认 `"zh"`）、`theme`（首次启动按系统深浅色解析后立即写入并固化，后续不监听 OS 主题变化）、`drawerWidth`（JS `parseFloat \|\| 400` 语义）。 |
| 自启项 | macOS `~/Library/LaunchAgents/portview.plist`、Windows `HKCU\...\Run\portview`、Linux `portview.desktop`（名称与原版一致）。 |

注意：旧版 GPUI 目录遗留的 `~/.portview/locale`（`zh-CN`）、`theme`、`show_net`、`close_to_quit` 散文件**不再读取**（为避免和原版 `settings.json` 冲突，统一走上述原版兼容格式）。

## 原版“小怪癖”的有意忠实保留

按“完全复刻、忠实对齐可观察行为”的目标，以下原版代码行为被刻意保留而非“修复”：

- 默认中文、托盘菜单固定中文、`MessageBox` 确认按钮固定中文“确定”且不区分 `type` 颜色图标。
- `MessageBox` 点遮罩可关但按 `Esc` 不关；`AboutDialog` 点遮罩和按 `Esc` 都不关（但若抽屉开着，Esc 仍会像原 window 监听一样关掉背后的抽屉）。
- 无 PID 右键项不禁用、右键菜单不随 Esc 关闭、非行区域右键不关闭已开菜单、右键菜单 150×60 估算可能贴边略溢出、表头首列 `padding-left:14px` 而首列单元格为 `8px`。
- 连续弹出 Toast 时，前一个 3s 定时器不会被清除，可能让后一条 Toast 提前消失（单例 Toast）。
- 关闭窗口隐藏后 macOS 不额外自研 `Reopen` 处理（与原版一致，主要靠托盘左键/“显示 PortView”/再次启动唤起）。

纯技术栈对应的必要转换（不改变可观察业务语义）：

1. 后端模型中的 base64 图标字符串改为内存 `Arc<gpui::Image>`；彩色 SVG 因 GPUI 内置 `svg()` 是单色 alpha-mask 管线，统一用 `resvg` 等比光栅化为全彩 PNG 后由 `img()` 绘制。
2. 原版 `public/exe.svg` 根标签为 `<g>` 且内嵌错位 `<!DOCTYPE>`（非法 XML），为兼容严格 XML 解析，用原文件全部 `<path>` 原色矢量路径生成了标准合法的 `assets/default-exe.svg`（80% 居中等比变换）。
3. `localeCompare` 用原生主/次字重比较（大小写不敏感主比较 + 小写优先次比较）近似浏览器默认 variant 排序，避免内嵌 WebView。
4. 异步耗时操作（socket 枚举、进程刷新、`kill` 命令等）全部在 GPUI `background_executor` 执行，不阻塞 UI 主线程。

## 环境要求

- **Rust ≥ 1.100**（edition 2024；GPUI Kit 1.1 官方要求）。
- **macOS 15+**，Xcode Command Line Tools（`netstat2` 在 macOS 需要 `libclang`/SDK 头文件生成 libproc 绑定）。
- **Windows 10+**，Visual Studio 2022 Build Tools（MSVC C++ 工作负载，不支持 GNU 工具链）、CMake 在 PATH；打 NSIS 包需安装 [NSIS](https://nsis.sourceforge.io/)（`choco install nsis`）。
- **Linux**（官方 GPUI Kit 在 Ubuntu 24.04 验证的系统依赖）：
  ```bash
  sudo apt-get update
  sudo apt-get install -y \
    gcc g++ clang libclang-dev pkg-config \
    libfontconfig-dev libwayland-dev libwebkit2gtk-4.1-dev \
    libxkbcommon-x11-dev libx11-xcb-dev libssl-dev libzstd-dev \
    vulkan-validationlayers libvulkan1
  ```
  运行需要 Wayland 或 X11 图形会话与正常 Vulkan 驱动。

## 构建、测试与运行

```bash
# 开发运行（首次编译依赖需要几分钟）
cargo run

# 类型检查与静态检查
cargo check --all-targets
cargo clippy --all-targets
cargo fmt --check

# 单元测试 + 本机非破坏性实测后端测试（自建回环监听端口验证枚举/追踪/调用链）
cargo test --all-targets

# 生产二进制（target/release/portview）
cargo build --release --bin portview
```

### 测试说明
测试覆盖：ID 规则与 `#n` 去重、四类筛选、两态排序与种子平局、差分状态机、真实跨刷新 5s 删除暂存与 5000ms 严格边界、筛选清空暂存、连续失败只弹一次框、统计口径、格式化规则（`>=100` 取整/否则 1 位小数、内存 2 位小数）、调用链导航栈 20 上限与返回/关闭语义、断链/根/三态渲染规则、追踪校验与端口优先/PID 回退、设置 JSON 默认值与字段合并、localStorage 镜像与 `parseFloat`、110 个文案键双语完整性与占位符替换，以及自建真实 TCP 监听端口在 `get_port_bindings`/`get_connections`/`get_process_details`/`get_process_lineage` 中的端到端验证。

## 打包分发

CI 工作流 `.github/workflows/build.yml` 对齐原版的触发方式（`v*` tag 与手动 `workflow_dispatch`）、6 个构建矩阵（Linux x64 `deb,rpm,appimage`、Linux ARM64 `deb,rpm`、macOS arm64/x64 `dmg`、Windows x64/arm64 `nsis`）、commit range Release notes 生成逻辑与 GitHub Release 发布。

本地打包命令（产物统一输出到 `target/release/bundle/`）：

- **macOS（`.app` + `.dmg`）**：
  ```bash
  bash scripts/bundle-macos.sh
  # 可选环境变量：CARGO_BUILD_TARGET、CODESIGN_IDENTITY（默认 "-" 即 ad-hoc 签名；"none" 跳过签名）
  ```
- **Windows（NSIS `.exe` 安装包，需先 `choco install nsis`）**：
  ```powershell
  powershell -ExecutionPolicy Bypass -File scripts/bundle-windows.ps1
  ```
  `build.rs` 会在 Windows 构建时自动把 `assets/icon.ico` 和 `0.0.7` 版本信息嵌入 `portview.exe`（仅 `ICON`/`VERSIONINFO`，不重复嵌入 manifest，由 GPUI 默认 `windows-manifest` 提供）。
- **Linux（`deb` / `rpm` / `appimage`）**：
  ```bash
  bash scripts/package-linux.sh deb rpm
  # AppImage 需 appimagetool（无 FUSE 的 CI 环境设 APPIMAGE_EXTRACT_AND_RUN=1）：
  APPIMAGETOOL=/path/to/appimagetool bash scripts/package-linux.sh appimage
  ```

## 代码结构

```text
src/
  main.rs             入口、单实例检查、WindowOptions(1280×768, show=false)、异步 open_window、关窗拦截
  app.rs              PortViewApp：异步任务/定时器编排、工具栏、状态栏、全局键盘/鼠标与 deferred 浮层
  state.rs            纯状态机：筛选、排序、ID、差分与删除暂存、导航栈、追踪决策（无 UI 依赖、可注入时间测试）
  backend.rs          sysinfo 0.40 + netstat2 0.11 后端直译：连接、详情、调用链、端口绑定、网速、杀进程、目录打开
  icon.rs             原版内存+磁盘图标缓存、三平台提取（macOS sips 不缩放、Win GDI、Linux desktop/icons）、SVG 全彩光栅化
  settings.rs         settings.json 读写与默认值、localStorage JSON 镜像、drawerWidth 规则、全局原子量
  format.rs           字节/速率/内存/CPU/时间/本地 toLocaleTimeString 格式化与 locale_compare
  theme.rs            tokens.css 全量浅深色板、阴影与焦点环、同步 gpui-component Theme 色值
  platform.rs         原生窗口 hide / show+unminimize+focus、macOS Dock 图标、Win32 图标、X11 map/unmap
  tray.rs             tray-icon + muda 中文托盘菜单、事件转发、auto-launch LaunchAgent 自启
  single_instance.rs  跨平台单实例锁 + 回环 TCP 二次启动激活通知
  dropdown.rs         自绘 DropdownSelect（捕获键盘、Esc 隔离、右缘防溢出、模运算导航）
  table.rs            uniform_list 虚拟化连接表、吸顶表头横向同步、列宽拖拽、行状态层叠、骨架屏/空态、滚动定位
  drawer.rs           右侧非模态详情抽屉与 LineageChain / 子进程渲染
  overlays.rs         右键菜单、AboutDialog、MessageBox、自绘 Notification Toast
  ui_common.rs        Lucide SVG 图标（旋转/定时旋转）、幽灵/迷你按钮、Tooltip、28px 输入框封装
locales/ui.yml        由 scripts/sync_locales.py 从原版 JSON 生成的 zh/en 完整文案
assets/               exe 默认图标、应用 PNG/icns/ico、托盘图标
packaging/            Info.plist、Windows RC/NSIS、Linux desktop/AppStream 元数据
scripts/              sync_locales.py、bundle-macos.sh、bundle-windows.ps1、package-linux.sh
```
