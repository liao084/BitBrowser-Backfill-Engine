# Backfill & Daily Collection Engine

基于 Playwright CDP 的数仓采集 RPA。项目围绕同一套稳定的 Worker、任务账本、异常隔离和页面回收能力，历史补采可连接 BitBrowser，也可接管已开启远程调试的 Edge、Chrome 等 Chromium 浏览器。

## 运行

Windows 客户目录中放置 `collector.exe` 和 `.env`。可通过 [Launcher GPUI](launcher-gpui/README.md) 保存并启动，或直接双击采集器。源码入口为 `collector.py`，运行时不接收模式或日期参数。新配置请显式填写以下字段。

```dotenv
RUN_MODE=dailyfill
TIME_TYPE=近30天
```

缺少 `RUN_MODE` 时默认 `dailyfill`，空值或非法值报错。历史补采请显式填写 `RUN_MODE=backfill`。启动器仅在 `dailyfill/` 和 `backfill/` 内按 `.env` 归类，文件夹名不覆盖配置。按模式参考 `dailyfill.env.example` 或 `backfill.env.example` 补齐原有业务字段。`TIME_TYPE` 控制页面选项，日常缺省为日，历史必填。选项无法唯一定位的页面不会领取任务。

| TIME_TYPE | dailyfill（日常） | backfill（历史） |
| --- | --- | --- |
| 日 | 按指定日期或偏移 | 含首尾，按 `chunk_days` 从早到晚分块，可设为 7 |
| 周 | 上个自然周，周一至周日 | 逐个完整自然周，注入周一至周日 |
| 月 | 上个自然月，月初同日起止 | 逐个完整自然月，月初同日起止 |
| 近7天 | 上周日同日起止 | 每天一个任务，当天同日起止 |
| 近30天 | 上月末同日起止 | 每天一个任务，当天同日起止 |

历史周、月只取完全落在每条配置范围内、已经结束的周期，最近优先。历史近7天和近30天逐日遍历输入范围，含首尾，忽略 `chunk_days`。例如 2026-12-21 至 2026-12-27，每张卡按 27 日至 21 日生成 7 个任务，平台分别从当天向前计算滚动窗口。日常近7天和近30天仍按上周日和上月末各取一个锚点，不补偿月份长度。

`daily_engine.py` 管理日常浏览器重启、登录预检和动态 Worker。`backfill_engine.py` 接管已登录页面并管理 CDP 会话。`collection_dates.py` 负责自然周期、日常任务标识和周控件。`MAX_ATTEMPTS=5` 含首次执行，失败立即回队。新进程不续跑。

## 开发和交付

```sh
uv sync --locked
uv run --locked python -m unittest -v test_collector
cd launcher-gpui
cargo test --locked
```

Windows 工作流构建 `collector.exe`、独立的 `daily_notify_agent.exe` 和包含 GPUI 的部署包。单独构建采集器可执行 `uv run --locked pyinstaller --clean --onefile --noconsole --name collector collector.py`。Go/Fyne 保留用于旧部署，未适配新入口。旧程序和新程序不要在同一客户目录并发运行。

- [历史补采架构与执行流程](ARCHITECTURE.md)
- [日常采集部署与配置](DAILY_MODE.md)
- [飞书巡检通知器](DAILY_NOTIFY_AGENT.md)
- [GPUI 部署、迁移和构建](launcher-gpui/README.md)

## 历史补采准备

历史补采的浏览器连接方式由 `.env` 决定：

- `BROWSER_TYPE=bitbrowser`：读取 `BITE_ID`，通过比特浏览器本地 API 获取 CDP 地址；
- `BROWSER_TYPE=external_cdp`：读取 `CDP_ADDRESS`，连接已经通过 `--remote-debugging-port` 开启远程调试的 Edge、Chrome 等 Chromium 浏览器。

两种方式都要求浏览器中已经准备好并登录 `datatoolcenter` Worker 页面。历史模式使用贯穿整次运行的共享队列，失败任务立即进入队尾，最多执行 `MAX_ATTEMPTS` 次。`BACKFILL_CDP_SESSION_LIFETIME_HOURS` 是停止领取新任务的软期限；在途任务收尾后按 `BACKFILL_MAX_CDP_REBUILDS` 重建 Playwright/CDP 会话，但不会例行关闭或重启 BitBrowser。重建前必须确认缓存端点仍属于初次连接的同一个浏览器；重建出的新会话会在 Worker 领取任务前清理残留业务页，初始会话不执行这一步。

历史模式还可通过 `WORKER_HEARTBEAT_SILENCE_SECONDS` 和 `BUSINESS_HEARTBEAT_SILENCE_SECONDS` 调整不同业务速度下的静默阈值；后者必须大于前者。

Backfill 与 Daily 共用 Context 级新页面观察器。普通业务页按 `GC_PAGE_URL_MARKERS` 进入心跳与静默回收；URL 命中 `mobile.yangkeduo.com` 的独立滑块页会通过 CDP 穿透 closed Shadow DOM，使用 OpenCV 边缘模板匹配计算缺口中心和置信度，再生成 Playwright 鼠标轨迹。单页最多识别 5 次；低于 `0.60` 的结果不执行拖动，而是刷新页面获取新图。无论滑块是否通过，该页面随后都会进入同一套 GC 监控，避免长期堆积。
