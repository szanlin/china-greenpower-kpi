# WSPViewer

各地区双细则考核指标（光伏 + 风电）桌面查看器，基于 gpui-kit 与 SQLite。

当前版本：`0.2.0`（Apache-2.0）。

## 功能

- **省级地图 + 指标卡**：左上角为内嵌简化省份地图，右上角为指标卡，下方区域按宽度自动换行。
- **光伏 / 风电双视角**：14 个区域 × 2 类能源，共 28 组区域能源组合、74 个场景、86 条指标。
- **指标详情**：考核阈值、考核方式、免考条件、元信息与原文引用同屏展示。
- **全文检索**：`Ctrl+K` 聚焦搜索框，基于 SQLite FTS5 搜索指标、场景和地区；`Esc` 清空。
- **离线只读**：应用以只读模式打开 `rules.db`，不修改数据库，不依赖网络。
- **字体与字号**：设置面板选择系统字体与字号，保存在本机配置目录。

## 下载与版本

版本下载页：<https://szanlin.github.io/china-greenpower-kpi/>

GitHub Releases：<https://github.com/szanlin/china-greenpower-kpi/releases>

| 平台 | 安装包 | 说明 |
| --- | --- | --- |
| Windows 10/11 64 位 | `WSPViewer_0.2.0_setup.exe` | NSIS 安装程序，含中文/英文界面、开始菜单与桌面快捷方式，已内置 `rules.db` |
| Ubuntu 24.04+ x86-64 | `wspviewer_0.2.0_amd64.deb` | 原生 .deb，含桌面入口、图标与系统数据目录数据库，已内置 `rules.db` |
| 独立数据文件 | `rules.db` | 与安装包内置数据相同的只读 SQLite 数据库，用于已有主程序、手动部署或替换损坏文件 |

独立数据库下载：<https://github.com/szanlin/china-greenpower-kpi/releases/download/v0.2.0/rules.db>

发布包内包含经校验的 `rules.db`。仓库源码不提交 `rules.db`，由发布工作流从 `wsp-data-v<version>` 数据 Release 下载压缩后的 `rules.db.gz`，校验 SHA-256 后解压并验证打包。主 Release 同时上传独立 `rules.db`；单独下载 Windows 主程序 `WSPViewer.exe` 时，请将 `rules.db` 放在同一目录，或使用 `--db` 指定路径。

发布资产尚未上传时，上述下载链接会返回 404；可按照下方“本地构建”生成安装包。

## 安装与启动

### Windows

运行 `WSPViewer_0.2.0_setup.exe`，按向导安装到 `%PROGRAMFILES64%\WSPViewer`。安装后可：

- 从开始菜单或桌面快捷方式启动 `WSPViewer`；
- 在“设置 → 应用”中卸载。

显式指定数据库：

```powershell
WSPViewer.exe --db D:\data\rules.db
```

### Ubuntu 24.04+

```bash
sudo apt install ./wspviewer_0.2.0_amd64.deb
WSPViewer
```

说明：Linux 包按 Ubuntu 24.04 构建并验证。`dpkg-shlibdeps` 给出的最低依赖为 `libc6 (>= 2.39)`，因此不承诺 Ubuntu 22.04 或更早版本的兼容性。

### 数据库查找顺序

`WSPViewer` 支持 `--db <路径>`、`--db=<路径>` 或第一个位置参数；显式路径严格使用，不做默认搜索。未指定时按以下顺序查找第一个存在的 `rules.db`：

1. 当前工作目录 `rules.db`
2. 可执行文件同目录 `rules.db`
3. 可执行文件同目录 `data/rules.db`
4. Linux：`/usr/share/wspviewer/rules.db`、`/usr/lib/wspviewer/rules.db`
5. Windows：`%PROGRAMDATA%/WSPViewer/rules.db`

找不到时，应用会列出搜索过的路径；Windows 使用原生对话框提示，Linux 输出到标准错误。

## 数据与免责声明

- 数据库 `rules.db` 约 3.5 MiB，当前实测计数：区域 28（光伏 14 / 风电 14）、场景 74、指标 86、原文文档 30、指标页码 159、官方链接 16、FTS 索引 86。
- 打包脚本通过 `packaging/validate-db.py` 执行 `PRAGMA quick_check`、必需表检查、计数检查与 FTS 查询冒烟测试。
- 指标、阈值与免考条件仅供查阅与内部核对，最终口径以官方发布的原文为准；请结合应用内“引用来源”和区域官方链接复核。

## 本地构建与测试

Rust 工具链需要 Rust stable。Linux 构建依赖见 `packaging/linux/apt-build-deps.txt`。

```bash
cargo test --offline --locked -p viewer
cargo build --release --offline --locked -p viewer
```

Windows 交叉构建需要 `x86_64-pc-windows-gnu` 目标、`mingw-w64` 与 `viewer/shaders` 目录：

```bash
GPUI_SHADERS_DIR="$PWD/viewer/shaders" \
  cargo build --release --offline --locked --target x86_64-pc-windows-gnu -p viewer
```

Linux 运行时图表/绘图相关共享库由系统图形栈动态加载，建议安装：`libegl1 libgl1 libvulkan1 libgl1-mesa-dri`。在 WSL + Xvfb 环境下测试时，请显式使用 X11：

```bash
env -u WAYLAND_DISPLAY DISPLAY=:99 target/release/WSPViewer --db rules.db
```

## 打包

准备根目录 `rules.db`（或设置 `WSP_DB_PATH`），然后执行：

```bash
WSP_DB_PATH="$PWD/rules.db" bash packaging/build-all.sh
```

产物输出到 `dist/`：

- `wspviewer_0.2.0_amd64.deb`（Ubuntu）
- `WSPViewer_0.2.0_setup.exe`（Windows NSIS 安装包）
- `WSPViewer.exe`（经 strip + UPX 压缩的 Windows 主程序，≤10 MiB）
- `rules.db`
- `SHA256SUMS`

仅构建单一平台时可设置 `SKIP_WINDOWS=1` 或 `SKIP_LINUX=1`。缺少 `rules.db` 时脚本会明确报错，不会生成缺数据的安装包。

## 自动化与 GitHub Pages

- `.github/workflows/release.yml`：在推送 `v*` 标签或手动触发时，安装依赖、从 `wsp-data-v<version>` 数据 Release 下载并校验 `rules.db.gz`、运行测试、构建 Linux/Windows 二进制与安装包，并发布 GitHub Release。
- `docs/index.html`、`docs/site.js`、`docs/versions.json`：版本下载页。启用 GitHub Pages（Deploy from branch: `main` / `/docs`）后，页面会优先读取 `versions.json`，并尝试通过 GitHub API 同步最新 Release 链接；接口失败时保留本地版本链接。
- 发布前需确认：仓库 Actions 已启用、当前版本对应的 `wsp-data-v<version>` 数据 Release 已上传 `rules.db.gz`、GitHub Pages 已设置为 `main` 分支 `docs/` 目录。

## 许可

Apache-2.0，详见 `LICENSE`。
