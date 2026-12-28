"""双击启动。只从程序同目录的 .env 选择采集模式与时间维度。"""

import logging
import os
import sys
from contextlib import contextmanager
from pathlib import Path

from dotenv import dotenv_values

from collection_dates import TIME_TYPES
from github_info import GIT_SHA

logger = logging.getLogger("BackfillEngine")
runtime_dir = (
    Path(sys.executable if getattr(sys, "frozen", False) else __file__).resolve().parent
)


@contextmanager
def _run_log(mode: str):
    """先确定模式再初始化日志，退出时只关闭本次创建的处理器。"""
    daily = mode == "dailyfill"
    filename = os.getenv("RPA_LOG_FILENAME") or (
        "daily_run.log" if daily else "backfill_run.log"
    )
    console = os.getenv("RPA_CONSOLE_LOGGING", "0" if daily else "1")
    formatter = logging.Formatter(
        "%(asctime)s [%(levelname)s] %(message)s", datefmt="%Y-%m-%d %H:%M:%S"
    )
    handlers = [logging.FileHandler(runtime_dir / filename, encoding="utf-8")]
    if sys.stderr is not None and console.lower() not in {"0", "false", "no"}:
        handlers.append(logging.StreamHandler())
    old_level = logger.level
    logger.setLevel(logging.INFO)
    try:
        for handler in handlers:
            handler.setFormatter(formatter)
            logger.addHandler(handler)
        logger.info("日志继续追加到: %s", runtime_dir / filename)
        yield
    finally:
        for handler in handlers:
            logger.removeHandler(handler)
            handler.close()
        logger.setLevel(old_level)


def _show_error(message: str) -> None:
    if sys.platform == "win32" and getattr(sys, "frozen", False):
        import ctypes

        ctypes.windll.user32.MessageBoxW(None, message, "采集启动失败", 0x10)
    elif sys.stderr is not None:
        print(message, file=sys.stderr)


def main() -> int:
    """统一入口不按文件名、系统变量或客户目录猜测。"""
    path = runtime_dir / ".env"
    try:
        if not path.is_file():
            raise FileNotFoundError(f"未找到 {path}，请在程序同目录配置 .env")
        values = dotenv_values(path, interpolate=False, encoding="utf-8-sig")
        mode = (values.get("RUN_MODE", "dailyfill") or "").strip()
        if mode not in ("dailyfill", "backfill"):
            raise ValueError(".env 的 RUN_MODE 仅支持 dailyfill 或 backfill")
        with _run_log(mode):
            try:
                dimension = (values.get("TIME_TYPE") or "").strip()
                if mode == "dailyfill" and not dimension:
                    dimension = "日"
                if dimension not in TIME_TYPES:
                    raise ValueError(
                        ".env 请设置 TIME_TYPE，支持 " + "、".join(TIME_TYPES)
                    )
                logger.info(
                    "程序版本: app=collector, git_sha=%s, RUN_MODE=%s, TIME_TYPE=%s",
                    GIT_SHA,
                    mode,
                    dimension,
                )
                if mode == "dailyfill":
                    from daily_engine import run_from_env
                else:
                    from backfill_engine import run_from_env
                return run_from_env(dimension)
            except (OSError, ValueError, OverflowError) as error:
                logger.error("采集启动或执行失败: %s", error)
                raise
    except (OSError, ValueError, OverflowError) as error:
        _show_error(str(error))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
