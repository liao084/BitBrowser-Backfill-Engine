# Backfill & Daily Collection Engine

基于 Playwright CDP 的数仓采集 RPA。项目围绕同一套稳定的 Worker、任务账本、异常隔离和页面回收能力，历史补采可连接 BitBrowser，也可接管已开启远程调试的 Edge、Chrome 等 Chromium 浏览器。

| 维度 | 日常采集 | 历史补采 |
| --- | --- | --- |
| 日度 | `daily_engine.py` 按配置的日期或偏移采集 | `backfill_engine.py` 按 `chunk_days` 拆分日期区间 |
| 周度 | `daily_engine_by_week.py` 采集上个自然周 | `backfill_engine_by_week.py` 补采区间内的完整自然周 |
| 月度 | `daily_engine_by_month.py` 采集上个自然月 | `backfill_engine_by_month.py` 补采区间内的完整自然月 |

日常采集在创建 Worker 前重启指定 BitBrowser，并按平台配置执行登录预检。历史补采连接已准备好 Worker 页的 BitBrowser 或外部 Chromium CDP。周、月入口沿用各自模式的 `.env` 和执行流程。

`daily_notify_agent.py` 是日常采集的旁路巡检器：它读取各客户目录中的 `.env`、`daily_run_status.json`、`daily_results.jsonl` 和 `daily_run.log`，定时发送一条可展开客户详情的本机飞书汇总卡片，不参与任何浏览器操作。

## 文档入口

- [历史补采架构与执行流程](ARCHITECTURE.md)
- [日常采集部署与配置说明](DAILY_MODE.md)
- [飞书巡检通知器说明](DAILY_NOTIFY_AGENT.md)
- [Go / Fyne 统一启动器：界面、部署与构建](launcher-go/README.md)

## 目录结构

```text
backfill/
  backfill_engine.py       # 日度补采入口与通用 Worker 能力
  backfill_engine_by_{week,month}.py # 周度和月度补采入口
  backfill_launcher.py     # Backfill 客户配置和实例启动 GUI
  browser_connector.py     # BitBrowser / 外部 Chromium CDP 连接器
  daily_engine.py          # 日度日常采集入口与登录预检编排
  daily_engine_by_{week,month}.py # 周度和月度日常采集入口
  dailyfill_launcher.py    # Dailyfill 客户配置和实例启动 GUI
  launcher-go/            # Go / Fyne 统一启动器，切换采集类型与日期维度
  auth_manager.py          # 登录预检编排与 AuthReport 汇总
  login_flows.py           # pkl Cookie、1688 等具体登录流程
  slider_motion_tools.py   # 拼多多 closed Shadow DOM 滑块识别与拖动
  browser_manager.py       # Bit 浏览器启动、关闭与 CDP 地址获取
  task_ledger.py           # JSONL 任务账本与重试结果汇总
  daily_run_status.py      # Daily 单次运行状态与跨进程归属保护
  daily_notify_agent.py    # 本机飞书巡检通知器
  backfill.env.example     # 历史补采配置模板
  dailyfill.env.example    # 日常采集配置模板
  backfill_launcher_config.example.json # Backfill Launcher 配置模板
  dailyfill_launcher_config.example.json # Dailyfill Launcher 配置模板
  notify_agent.env.example # 飞书通知器配置模板
  sync_backfill_engine.bat # 同步 Backfill _release Engine 到客户目录
  sync_daily_engine.bat    # 同步 Dailyfill _release Engine 到客户目录
```

真实 `.env`、Cookie、日志、JSONL 账本、Daily 运行状态和 PyInstaller 产物均不会提交到仓库。

手工新建客户任务时，历史补采复制 `backfill.env.example` 为 `.env`，日常采集复制 `dailyfill.env.example` 为 `.env`；两份模板只保留各自模式需要的字段。

## 开发与打包

项目要求 Python 3.12 或更高版本；依赖版本以 `uv.lock` 为可复现构建基准。

```powershell
uv sync --locked

# 历史补采
uv run pyinstaller --onefile --name backfill_engine backfill_engine.py

# 日常采集
uv run pyinstaller --onefile --noconsole --name daily_engine daily_engine.py

# Backfill 客户实例管理器
uv run pyinstaller --onefile --noconsole --name backfill_launcher backfill_launcher.py

# Dailyfill 客户实例管理器
uv run pyinstaller --onefile --noconsole --name dailyfill_launcher dailyfill_launcher.py

# 飞书巡检通知器
uv run pyinstaller --onefile --name daily_notify_agent daily_notify_agent.py
```

部署时将对应 EXE 与其配置文件放在同一目录：`backfill_engine.exe` 和 `daily_engine.exe` 使用 `.env`，`daily_notify_agent.exe` 使用 `notify_agent.env`。

GitHub Actions 的 `Build Windows Executables` 提供六个采集引擎的 Windows 产物，可手动运行。周、月产物沿用上表中的入口文件名，例如 `daily_engine_by_week.exe` 和 `backfill_engine_by_month.exe`。CI 也提供日度 Python Launcher 部署包，包含对应的日度引擎、配置模板和同步脚本。

Go / Fyne 的 `Launcher.exe` 单独交叉构建，放在 `dailyfill`、`backfill` 和四个带 `_by_week`、`_by_month` 后缀目录的共同父目录。两个日度目录的 `_release` 分别提供 `dailyfill_launcher_config.json` 和 `backfill_launcher_config.json`，周、月可复用它们，也可通过各自 `_release` 内的同名 JSON 覆盖。各入口始终从对应目录的 `_release` 同步采集引擎。 [统一启动器部署与构建](launcher-go/README.md)

Launcher 可以先保存平台留空的基础 `.env`，方便之后人工补充特化字段。Engine 启动时仍会执行必填校验。Launcher 再次保存会重写 `.env`，因此人工维护的帐密、额外平台和其他特化项需要重新核对。

历史补采的浏览器连接方式由 `.env` 决定：

- `BROWSER_TYPE=bitbrowser`：读取 `BITE_ID`，通过比特浏览器本地 API 获取 CDP 地址；
- `BROWSER_TYPE=external_cdp`：读取 `CDP_ADDRESS`，连接已经通过 `--remote-debugging-port` 开启远程调试的 Edge、Chrome 等 Chromium 浏览器。

两种方式都要求浏览器中已经准备好并登录 `datatoolcenter` Worker 页面。历史模式使用贯穿整次运行的共享队列，失败任务立即进入队尾，最多执行 `MAX_ATTEMPTS` 次。`BACKFILL_CDP_SESSION_LIFETIME_HOURS` 是停止领取新任务的软期限；在途任务收尾后按 `BACKFILL_MAX_CDP_REBUILDS` 重建 Playwright/CDP 会话，但不会例行关闭或重启 BitBrowser。重建前必须确认缓存端点仍属于初次连接的同一个浏览器；重建出的新会话会在 Worker 领取任务前清理残留业务页，初始会话不执行这一步。

历史模式还可通过 `WORKER_HEARTBEAT_SILENCE_SECONDS` 和 `BUSINESS_HEARTBEAT_SILENCE_SECONDS` 调整不同业务速度下的静默阈值；后者必须大于前者。

Backfill 与 Daily 共用 Context 级新页面观察器。普通业务页按 `GC_PAGE_URL_MARKERS` 进入心跳与静默回收；URL 命中 `mobile.yangkeduo.com` 的独立滑块页会通过 CDP 穿透 closed Shadow DOM，使用 OpenCV 边缘模板匹配计算缺口中心和置信度，再生成 Playwright 鼠标轨迹。单页最多识别 5 次；低于 `0.60` 的结果不执行拖动，而是刷新页面获取新图。无论滑块是否通过，该页面随后都会进入同一套 GC 监控，避免长期堆积。
