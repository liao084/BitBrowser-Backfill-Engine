# Launcher GPUI

与 `launcher-go` 并列的 Rust / GPUI Kit 启动器预览。窗口默认 1080 × 760，客户配置与任务清单之间的分隔线可拖动。支持日常和补采的日、周、月入口、客户搜索、报告时分输入、任务排序、批量编辑和删除撤销。补采日期框可直接键入 `YYYY-MM-DD`，单击会展开中文单月日历，点击年月可快速跳转。「最近完整区间」可同时填写开始和结束日期。日度补采清单单独显示区块天数。

## 配置与部署

Windows 将 `Launcher GPUI.exe` 放在六个业务目录的共同父目录。Mac 应用从 `.app` 外层寻找同样的目录。

| 入口 | 日常目录 | 补采目录 |
| --- | --- | --- |
| 日度 | `dailyfill` | `backfill` |
| 周度 | `dailyfill_by_week` | `backfill_by_week` |
| 月度 | `dailyfill_by_month` | `backfill_by_month` |

每个入口读取对应的 `_release` 引擎。两份日度 Launcher JSON 可为周、月提供默认值。周、月在各自的 `_release` 放同名 JSON 即可覆盖。客户目录从当前入口递归发现，保存时写回实际位置。`.env` 中未编辑的额外字段会保留。左侧直接显示运行参数和业务平台，平台可勾选，额外匹配规则填入「其他 URL 标识」，多个标识用逗号分隔。

「预览 / 编辑 .env」打开当前客户的配置草稿。「应用修改」将修改带回表单，「保存配置」写入客户目录，结果在窗口顶部短暂显示。Windows 上的「保存并启动」会在独立控制台启动客户引擎，Launcher 窗口可继续操作。

日常采集的 Launcher JSON 模板提供七种主动登录平台。勾选平台后，在 `PLATFORMS` 的 `auth_params` 中填写 `username`、`password`，以及平台需要的 `shop_name`。账号信息随客户 `.env` 保存。新模板的 `markers` 留空，部署时按业务页补充。编辑 `.env` 时，JSON 字符串中的单引号和需要保留的 `${...}` 可分别写成 `\u0027` 和 `\u0024{...}`，以兼容外层引号和 dotenv 变量展开。

历史补采也可勾选这七个平台。保存会把补采 Launcher JSON 中所选平台的 `markers` 和「其他 URL 标识」去重合并到 `GC_PAGE_URL_MARKERS`，供 GC 匹配业务页。平台名称随客户配置保存，模板暂时没有 marker 时也能记住勾选。之后补上 marker，重新打开 Launcher 并保存客户配置即可带入。

## 应用图标

Launcher 图标采用 [GPUI Kit 的官方标识](https://github.com/longbridge/gpui-kit/blob/main/website/public/logo.svg)，加上浅蓝底板以适配任务栏和桌面背景。

## 构建

在项目目录执行以下命令，Mac 需要 Rust stable 和 Apple Command Line Tools。

```sh
sh build-mac.sh
```

打开 `dist/Launcher GPUI.app`。脚本在 `dist` 准备六个部署目录和两份脱敏 JSON。Mac 可验证界面和配置保存。也可传入业务目录的共同父目录来调试。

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
