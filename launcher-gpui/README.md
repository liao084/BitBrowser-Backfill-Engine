# Launcher GPUI

## 部署与迁移

```text
部署目录/
  Launcher GPUI.exe
  sync_collector.bat
  _release/collector.exe
  dailyfill/_release/dailyfill_launcher_config.json
  backfill/_release/backfill_launcher_config.json
  dailyfill/客户甲/.env
  backfill/客户甲/.env
```

解压后双击启动器。启动和“刷新客户”各扫描一次 `dailyfill/` 与 `backfill/`，以含有 `.env` 的实际子目录为客户。模式和日期按钮只筛选客户，切换前请先保存编辑。空分类可以直接新建客户。

- 保存写入 `RUN_MODE` 与 `TIME_TYPE`，优先同步父目录 `_release/collector.exe`。若缺失，兼容当前业务目录 `_release/collector.exe`。旧 JSON 的 `engine_filename` 不再控制程序选择。缺少引擎可单独保存配置，不能启动。
- 允许自行嵌套分组，例如 `dailyfill/dailyfill_by_week/客户甲/.env`。目录名不决定分类，同名客户按完整相对路径区分。将旧平级周月目录移入任一根后刷新。跳过 `_release`、临时目录、符号链接、Windows 目录联接及其他平级目录。
- 按 `.env` 的 `RUN_MODE` 和 `TIME_TYPE` 归类。缺少模式一律视为日常，日常缺日期维度视为日。历史必须显式设置 `RUN_MODE=backfill` 并指定维度。非法配置可在“配置问题”查看，修正后刷新。模板中的客户名不单独生成客户。
- 新建客户默认在当前模式的根下，保存时写入两个字段。修改分类请用“预览 / 编辑 .env”，切换模式要同时配置对应任务及参数。保存后更新归类，已有客户仍写回原位置。
- Launcher 递归发现客户并写回原位置。检查一次预览和业务平台配置再保存。已存在的日志、账本和旧采集程序不会被清理。`sync_collector.bat` 可批量更新已有客户的程序，不写配置。先迁移旧配置，再更换计划任务指向的程序。
- 客户支持搜索、新建和平台选择。任务可拖动排序、靠近边缘自动滚动、Shift 连选、批量更新、撤销删除。日常日度显示偏移，历史日度显示区块天数。历史支持手输日期或选择日历。历史近7天、近30天逐日补采，每张卡从结束日倒序至开始日，每天一个任务。填入上周或上月只设置起止日期。切换维度不会删除清单中的日期和分块设置。
- Windows 的“保存并启动”检查目标进程，向客户目录同步程序并从该目录启动。Mac 只编辑配置。使用独立的演示目录，勿把示例数据当作业务配置。

日常采集的 Launcher JSON 模板提供七种主动登录平台。勾选平台后，在 `PLATFORMS` 的 `auth_params` 中填写 `username`、`password`，以及平台需要的 `shop_name`。账号信息随客户 `.env` 保存。部署时按业务页核对 `markers`。编辑 `.env` 时，JSON 字符串中的单引号和需要保留的 `${...}` 可分别写成 `\u0027` 和 `\u0024{...}`，以兼容外层引号和 dotenv 变量展开。

历史补采也可勾选配置中的平台。保存会把补采 Launcher JSON 中所选平台的 `markers` 和「其他 URL 标识」去重合并到 `GC_PAGE_URL_MARKERS`，供 GC 匹配业务页。平台名称随客户配置保存，模板暂时没有 marker 时也能记住勾选。之后补上 marker，重新打开 Launcher 并保存客户配置即可带入。

## 应用图标

Launcher 图标采用 [GPUI Kit 的官方标识](https://github.com/longbridge/gpui-kit/blob/main/website/public/logo.svg)，加上浅蓝底板以适配任务栏和桌面背景。

## 构建

在项目目录执行以下命令，Mac 需要 Rust stable 和 Apple Command Line Tools。

```sh
sh build-mac.sh
```

打开 `dist/Launcher GPUI.app`。脚本在 `dist` 准备两个业务目录和两份脱敏 JSON。Mac 可验证界面和配置保存。也可传入业务目录的共同父目录来调试。

```sh
cargo run -- /path/to/deployment-parent
```

在 Mac 交叉构建 Windows x64 预览版需要 MinGW-w64 和 Rust Windows GNU 目标。

```sh
rustup target add x86_64-pc-windows-gnu
sh build-windows.sh
```

产物位于 `dist/windows/Launcher GPUI.exe`。它使用 GPUI 的开发构建，在 Windows 启动时从 EXE 内嵌的源码编译着色器。`vendor/gpui-pre-windows` 基于 crates.io 的 `gpui-pre-windows` 0.3.12，修改 `directx_renderer.rs` 以移除运行时对构建机源码路径的依赖。EXE 文件头、GUI 子系统和图标可在 Mac 上检查。目标机上的渲染、配置保存、引擎同步与启动需要 Windows 实测。

Windows 上如果启动时发生 Rust panic，可在 `%TEMP%\launcher-gpui-error.log` 查看错误详情。

### Windows 首屏验收

`build.rs` 给 Windows 版 `launcher-gpui` 嵌入图标资源 1，并将默认栈预留设为 8 MiB。初始提交量沿用链接器默认值。MSVC 构建用 `/STACK:8388608`，MinGW 构建用 `-Wl,--stack,8388608`。主线程读取 EXE 头中的栈设置，无需设置 `RUST_MIN_STACK`。

1. 在 Windows 的新空目录解压完整测试包，保留随包提供的两份示例配置。不要复制客户目录、账户或已有的 `.env`。
2. 检查 EXE 图标，双击 `Launcher GPUI.exe`。确认首屏文字、控件完整显示，等待至少 30 秒，窗口仍能响应。
3. 切换日常和历史模式，检查五个日期按钮，调整窗口大小再关闭。全程无需保存配置或启动采集。
4. 如窗口闪退，查看“事件查看器 → Windows 日志 → 应用程序”中的异常代码。栈溢出为 `0xC00000FD`，可能没有 Rust panic 日志。
