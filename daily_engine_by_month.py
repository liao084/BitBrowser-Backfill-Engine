"""沿用日常采集 .env，在月维度固定采集上一个自然月。"""

import asyncio
import sys
from collections.abc import Sequence
from datetime import date, timedelta
from typing import Any

from daily_engine import DailyEngine, load_daily_runtime_config, logger
from github_info import GIT_SHA


class MonthlyEngine(DailyEngine):
    """每张卡片生成一个上月任务，日期注入沿用 DailyEngine。"""

    def __init__(
        self,
        bite_id: str,
        gc_page_url_markers: Sequence[str],
        **kwargs: Any,
    ):
        kwargs["time_type"] = "月"
        super().__init__(bite_id, gc_page_url_markers, **kwargs)

    def build_daily_tasks(
        self,
        tasks_config: Sequence[dict[str, Any]],
        target_date: str | None = None,
    ) -> list[dict[str, Any]]:
        """固定使用上月 1 日，忽略日模式的指定日期和偏移。"""
        previous_month_end = date.today().replace(day=1) - timedelta(days=1)
        month_start = previous_month_end.replace(day=1).isoformat()
        cards = [{"card_id": config["card_id"]} for config in tasks_config]
        tasks = super().build_daily_tasks(cards, target_date=month_start)
        for task in tasks:
            task["task_id"] = f"card-{task['card']}_month_{month_start}"
        return tasks


def main() -> int:
    logger.info("程序版本: app=daily_engine_by_month, git_sha=%s", GIT_SHA)
    try:
        config = load_daily_runtime_config()
    except (OSError, ValueError) as error:
        logger.error("月度日常采集配置加载失败: %s", error)
        return 1

    engine = MonthlyEngine(
        bite_id=config.bite_id,
        gc_page_url_markers=config.gc_page_url_markers,
        worker_count=config.worker_count,
        max_attempts=config.max_attempts,
        cookie_dir=config.cookie_dir,
        task_url=config.task_url,
        keep_browser_after_run=config.keep_browser_after_run,
        worker_heartbeat_silence_seconds=config.worker_heartbeat_silence_seconds,
        business_heartbeat_silence_seconds=config.business_heartbeat_silence_seconds,
    )
    succeeded = asyncio.run(engine.run_daily(config.daily_tasks, config.platforms))
    return 0 if succeeded else 1


if __name__ == "__main__":
    sys.exit(main())
