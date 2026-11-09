"""使用 Backfill 的 .env 补采完整自然月，接管已处于月维度的 Worker 页面。"""

import asyncio
import sys
from calendar import monthrange
from datetime import date, timedelta

from backfill_engine import BackfillEngine, load_runtime_config, logger
from browser_connector import BitBrowserConnector, ExternalCdpConnector
from github_info import GIT_SHA


class MonthlyBackfillEngine(BackfillEngine):
    """每个完整且已结束的自然月生成一个任务，最近月优先。"""

    def generate_date_chunks(
        self, start_date_str: str, end_date_str: str, chunk_days: int = 3
    ) -> list[tuple[str, str]]:
        """按自然月拆分，忽略 chunk_days。月初和月末用于判定完整性。"""
        start = date.fromisoformat(start_date_str)
        end = date.fromisoformat(end_date_str)
        if start > end:
            raise ValueError(f"月补采开始日期不能晚于结束日期：{start} 至 {end}")

        previous_month_end = date.today().replace(day=1) - timedelta(days=1)
        end = min(end, previous_month_end)
        month_start = start.replace(day=1)
        chunks = []
        while month_start <= end:
            month_end = month_start.replace(
                day=monthrange(month_start.year, month_start.month)[1]
            )
            if start <= month_start and month_end <= end:
                # 月度控件接收 YYYY-MM-DD，显示为 YYYY-MM。
                month_date = month_start.isoformat()
                chunks.append((month_date, month_date))
            month_start = month_end + timedelta(days=1)

        chunks.reverse()
        return chunks


def main() -> int:
    logger.info("程序版本: app=backfill_engine_by_month, git_sha=%s", GIT_SHA)
    try:
        config = load_runtime_config()
    except (OSError, ValueError) as error:
        logger.error("月度补采配置加载失败: %s", error)
        return 1

    if config.browser_type == "bitbrowser":
        connector = BitBrowserConnector(config.bite_id or "")
    else:
        connector = ExternalCdpConnector(config.cdp_address or "")

    engine = MonthlyBackfillEngine(
        config.bite_id,
        gc_page_url_markers=config.gc_page_url_markers,
        browser_connector=connector,
        worker_heartbeat_silence_seconds=config.worker_heartbeat_silence_seconds,
        business_heartbeat_silence_seconds=config.business_heartbeat_silence_seconds,
        max_attempts=config.max_attempts,
        cdp_session_lifetime_hours=config.cdp_session_lifetime_hours,
        max_cdp_rebuilds=config.max_cdp_rebuilds,
    )
    asyncio.run(engine.run(config.tasks_config))
    return 0


if __name__ == "__main__":
    sys.exit(main())
