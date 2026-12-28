"""离线回归：临时配置和账本，不打开浏览器，不访问平台。"""

import asyncio
import os
import subprocess
import tempfile
import time
import unittest
from datetime import date
from pathlib import Path
from unittest.mock import AsyncMock, Mock, patch

import backfill_engine as history
import collection_dates as dates
import collector
import daily_engine as daily
import daily_notify_agent as notify
from task_ledger import TaskLedger


class FixedDate(date):
    @classmethod
    def today(cls):
        return cls(2026, 12, 15)


class CollectorTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.env = self.root / ".env"
        self.enterContext(
            patch.dict(os.environ, {"RPA_CONSOLE_LOGGING": "0"}, clear=True)
        )
        for module in (collector, daily, history):
            self.enterContext(patch.object(module, "runtime_dir", self.root))
        for module in (daily, history, dates, notify):
            self.enterContext(patch.object(module, "date", FixedDate))
        self.error = self.enterContext(patch.object(collector, "_show_error"))
        for target in (
            "socket.create_connection",
            "daily_engine.async_playwright",
            "backfill_engine.async_playwright",
            "requests.sessions.Session.request",
        ):
            guard = self.enterContext(patch(target, side_effect=AssertionError(target)))
            self.addCleanup(guard.assert_not_called)

    def configure(self, mode, dimension, start="2026-11-28", end="2026-12-17"):
        lines = ["BITE_ID=synthetic", 'GC_PAGE_URL_MARKERS=["offline.invalid"]']
        if mode:
            lines.append("RUN_MODE=" + mode)
        if dimension:
            lines.append("TIME_TYPE=" + dimension)
        if mode != "backfill":
            lines.extend(
                [
                    "WORKER_COUNT=1",
                    "MAX_ATTEMPTS=5",
                    "TARGET_DATE_OFFSET_DAYS=1",
                    "COOKIE_DIR=unused",
                    "TARGET_DATE=2026-04-01",
                    'PLATFORMS=[{"name":"stub","home_url":"https://offline.invalid"}]',
                    'DAILY_TASKS=[{"card_id":9,"date":"2026-04-10"}]',
                ]
            )
        if mode != "dailyfill":
            lines.append(
                f'TASKS_CONFIG=[{{"card":9,"start":"{start}","end":"{end}","chunk_days":7}}]'
            )
        self.env.write_text("\n".join(lines) + "\n", encoding="utf-8-sig")

    def plan(self):
        # 在浏览器编排边界截取实例，走实际配置加载、核心构造及任务生成。
        plans = []

        async def daily_plan(engine, tasks, platforms, target_date=None):
            plans.append(
                ("dailyfill", engine, engine.build_daily_tasks(tasks, target_date))
            )
            return True

        async def history_plan(engine, tasks):
            plans.append(("backfill", engine, engine.build_tasks(tasks)))

        with (
            patch.object(daily.DailyEngine, "run_daily", daily_plan),
            patch.object(history.BackfillEngine, "run", history_plan),
        ):
            code = collector.main()
        self.assertEqual(code, 0, self.error.call_args)
        self.assertEqual(len(plans), 1)
        mode, engine, tasks = plans[0]
        self.assertEqual(engine.max_attempts, 5)
        log = "daily_run.log" if mode == "dailyfill" else "backfill_run.log"
        self.assertIn(
            "TIME_TYPE=" + engine.time_type,
            (self.root / log).read_text(encoding="utf-8"),
        )
        return mode, engine.time_type, tasks

    def test_dailyfill(self):
        cases = {
            "日": ("04-10", "04-10", "2026-04-10"),
            "周": ("12-07", "12-13", "week_2026-12-07_2026-12-13"),
            "月": ("11-01", "11-01", "month_2026-11-01"),
            "近7天": ("12-13", "12-13", "2026-12-13"),
            "近30天": ("11-30", "11-30", "2026-11-30"),
        }
        for dimension, (start, end, suffix) in cases.items():
            with self.subTest(dimension=dimension):
                self.configure("dailyfill", dimension)
                mode, actual, tasks = self.plan()
                self.assertEqual((mode, actual), ("dailyfill", dimension))
                (task,) = tasks
                self.assertEqual(
                    (task["start"], task["end"]), ("2026-" + start, "2026-" + end)
                )
                self.assertEqual(task["task_id"], "card-9_" + suffix)
        self.assertFalse((self.root / "backfill_run.log").exists())

    def test_backfill(self):
        cases = {
            "日": [("11-28", "12-04"), ("12-05", "12-11"), ("12-12", "12-17")],
            "周": [("12-07", "12-13"), ("11-30", "12-06")],
            "月": [("11-01", "11-01"), ("10-01", "10-01")],
        }
        for dimension, periods in cases.items():
            with (
                self.subTest(dimension=dimension),
                patch.dict(os.environ, {"RUN_MODE": "dailyfill"}),
            ):
                if dimension == "月":
                    self.configure("backfill", dimension, "2026-09-02", "2027-01-31")
                else:
                    self.configure("backfill", dimension)
                mode, actual, tasks = self.plan()
                self.assertEqual((mode, actual), ("backfill", dimension))
                expected = [("2026-" + a, "2026-" + b) for a, b in periods]
                self.assertEqual([(t["start"], t["end"]) for t in tasks], expected)
                self.assertEqual(
                    [t["task_id"] for t in tasks],
                    [f"card-9_{a}_{b}" for a, b in expected],
                )
        self.assertFalse((self.root / "daily_run.log").exists())

    def test_rolling_backfill_inclusive_newest_first(self):
        cases = [
            [f"2026-12-{day}" for day in range(27, 20, -1)],
            ["2024-02-29"],
            ["2024-03-01", "2024-02-29", "2024-02-28"],
            ["2025-01-01", "2024-12-31"],
            ["2026-11-02", "2026-11-01", "2026-10-31"],
        ]
        for dimension in ("近7天", "近30天"):
            for days in cases:
                with (
                    self.subTest(dimension=dimension, dates=days),
                    patch.object(
                        FixedDate, "today", return_value=FixedDate(2027, 1, 1)
                    ),
                    patch.dict(os.environ, {"RUN_MODE": "dailyfill"}),
                ):
                    self.configure("backfill", dimension, days[-1], days[0])
                    mode, actual, tasks = self.plan()
                    self.assertEqual((mode, actual), ("backfill", dimension))
                    self.assertEqual(
                        [(t["start"], t["end"], t["task_id"]) for t in tasks],
                        [(d, d, f"card-9_{d}_{d}") for d in days],
                    )
                    self.assertIsNone(notify.inspect_client(self.env, {}))
            with self.assertRaises(ValueError):
                dates.backfill_periods(
                    dimension, date(2026, 1, 2), date(2026, 1, 1), FixedDate.today()
                )

    def test_rolling_backfill_overlap_and_card_identity(self):
        for dimension in ("近7天", "近30天"):
            engine = history.BackfillEngine(
                "fake", ["offline.invalid"], time_type=dimension
            )
            rows = [
                {
                    "card": card,
                    "start": "2026-12-21",
                    "end": "2026-12-27",
                    "chunk_days": chunk,
                }
                for card, chunk in [(9, 1), (10, 30)]
            ]
            rows.append({"card": 9, "start": "2026-12-23", "end": "2026-12-25"})
            with self.assertLogs("BackfillEngine", level="WARNING"):
                tasks = engine.build_tasks(rows)
            self.assertEqual(
                [t["task_id"] for t in tasks],
                [
                    f"card-{card}_2026-12-{day}_2026-12-{day}"
                    for card in (9, 10)
                    for day in range(27, 20, -1)
                ],
            )

    def test_daily_anchor_and_notifier_boundaries(self):
        for today, dimension, anchor in [
            (FixedDate(2026, 12, 28), "近7天", "2026-12-27"),
            (FixedDate(2024, 3, 1), "近30天", "2024-02-29"),
            (FixedDate(2027, 1, 1), "近30天", "2026-12-31"),
        ]:
            with (
                self.subTest(today=today, dimension=dimension),
                patch.object(FixedDate, "today", return_value=today),
            ):
                self.configure("dailyfill", dimension)
                _, _, tasks = self.plan()
                self.assertEqual(
                    [(t["start"], t["end"]) for t in tasks], [(anchor, anchor)]
                )
                self.assertEqual(
                    list(notify.expected_tasks(notify.read_env(self.env))),
                    [tasks[0]["task_id"]],
                )
                self.assertEqual(tasks[0]["task_id"], f"card-9_{anchor}")

    def test_default_day_and_notifier(self):
        for dimension in ("", *dates.TIME_TYPES):
            with self.subTest(dimension=dimension):
                self.configure("dailyfill", dimension)
                _, actual, tasks = self.plan()
                self.assertEqual(actual, dimension or "日")
                expected = notify.expected_tasks(notify.read_env(self.env))
                self.assertEqual(list(expected), [task["task_id"] for task in tasks])
                self.assertIn(
                    "完成",
                    notify.task_detail_line(
                        {**next(iter(expected.values())), "status": "完成"}
                    ),
                )
        self.configure("backfill", "周")
        self.assertIsNone(notify.inspect_client(self.env, {}))

    def test_legacy_env_defaults_in_actual_entry(self):
        for mode, dimension, expected in [
            ("", "'日'", "日"),
            ("", "", "日"),
            ("' dailyfill '", '" 近30天 "', "近30天"),
        ]:
            self.configure(mode, dimension)
            with patch.dict(os.environ, {"RUN_MODE": "backfill"}):
                actual_mode, actual_period, tasks = self.plan()
            self.assertEqual((actual_mode, actual_period), ("dailyfill", expected))
            self.assertEqual(
                list(notify.expected_tasks(notify.read_env(self.env))),
                [task["task_id"] for task in tasks],
            )

    def test_notification_tree_scope(self):
        for name in (
            "dailyfill/dailyfill_by_week/a",
            "backfill/group/a",
            "dailyfill/_release/skip",
            "backfill/.cache/skip",
            "backfill/tmp/skip",
            "dailyfill_by_week/old",
            "other/skip",
            "dailyfill",
        ):
            folder = self.root / name
            folder.mkdir(parents=True, exist_ok=True)
            (folder / ".env").write_text("TIME_TYPE='日'", encoding="utf-8")
        first = self.root / "dailyfill/dailyfill_by_week/a/.env"
        second = self.root / "backfill/group/a/.env"
        if os.name != "nt":
            (self.root / "dailyfill/link").symlink_to(self.root / "other")
            (self.root / "backfill/env-link").mkdir()
            (self.root / "backfill/env-link/.env").symlink_to(first)
        settings = self.root / "dailyfill/notify_agent.env"
        settings.write_text("CLIENTS_ROOT=", encoding="utf-8")
        cfg = notify.load_config(settings)
        self.assertEqual(
            set(notify.client_files(cfg["clients_root"])),
            {first.resolve(), second.resolve()},
        )
        self.assertEqual(
            notify.client_files(self.root / "dailyfill", single_tree=True), [first]
        )
        first.write_text("RUN_MODE=' backfill '", encoding="utf-8")
        self.assertIsNone(notify.inspect_client(first, cfg))
        for bad in ("RUN_MODE=other", "RUN_MODE=", "TIME_TYPE=年"):
            second.write_text(bad, encoding="utf-8")
            self.assertEqual(
                notify.inspect_client_safe(second, cfg)["status"], "配置异常"
            )
        second.write_text(
            "TIME_TYPE='日'\nREPORT_READY_TIME=00:00\nDAILY_TASKS='[{\"card_id\":9}]'",
            encoding="utf-8",
        )
        with (
            patch.object(notify, "send_feishu") as send,
            patch.object(notify, "build_card", wraps=notify.build_card) as build,
        ):
            notify.run_once(cfg)
        send.assert_called_once()
        included = build.call_args.args[0]
        self.assertEqual(len(included), 1)
        self.assertEqual(included[0]["total"], 1)
        first.write_text(second.read_text(encoding="utf-8"), encoding="utf-8")
        with (
            patch.object(notify, "send_feishu"),
            patch.object(notify, "build_card", wraps=notify.build_card) as build,
        ):
            notify.run_once(cfg)
        self.assertEqual(
            {item["customer"] for item in build.call_args.args[0]},
            {
                str(first.parent.relative_to(self.root)),
                str(second.parent.relative_to(self.root)),
            },
        )

    def test_invalid_configuration_fails_before_browser(self):
        self.assertEqual(collector.main(), 1)
        self.assertIn(".env", self.error.call_args.args[0])
        for mode, dimension, field in [
            ("'  '", "日", "RUN_MODE"),
            ("daily", "月", "RUN_MODE"),
            ("backfill", "", "TIME_TYPE"),
            ("dailyfill", "年", "TIME_TYPE"),
            ("backfill", "周末", "TIME_TYPE"),
        ]:
            self.configure(mode, dimension)
            self.assertEqual(collector.main(), 1)
            self.assertIn(field, self.error.call_args.args[0])
        self.configure("backfill", "日", "2026-11-11", "2026-11-10")
        self.assertEqual(collector.main(), 1)
        self.assertIn("TASKS_CONFIG", self.error.call_args.args[0])
        self.assertFalse((self.root / "backfill_results.jsonl").exists())

    def test_day_priority_and_duplicates(self):
        engine = daily.DailyEngine("fake", ["offline.invalid"])
        cards = [
            {"card_id": 1, "date": "2026-04-01"},
            {"card_id": 2, "target_date_offset_days": 0},
            {"card_id": 3},
            {"card_id": 3},
        ]
        self.assertEqual(
            [t["start"] for t in engine.build_daily_tasks(cards)],
            ["2026-04-01", "2026-12-15", "2026-12-14"],
        )
        self.assertEqual(
            [t["start"] for t in engine.build_daily_tasks(cards, "2026-06-30")],
            ["2026-04-01", "2026-06-30", "2026-06-30"],
        )
        for bad in (0, -1, False, "7"):
            with self.assertRaises(ValueError):
                engine.generate_date_chunks("2026-01-01", "2026-02-01", bad)

    def test_period_boundaries(self):
        self.assertEqual(
            dates.previous_period("近30天", date(2024, 3, 1)), ("2024-02-29",) * 2
        )
        self.assertEqual(
            dates.previous_period("周", date(2025, 1, 6)), ("2024-12-30", "2025-01-05")
        )
        self.assertEqual(
            dates.previous_period("近7天", date(2025, 1, 5)), ("2024-12-29",) * 2
        )
        for dimension in ("月", "周"):
            self.assertEqual(
                dates.backfill_periods(
                    dimension, date(2026, 11, 29), date(2026, 12, 4), FixedDate.today()
                ),
                [],
            )
        self.assertEqual(
            dates.backfill_periods(
                "月", date(2024, 2, 1), date(2024, 2, 29), date(2024, 2, 29)
            ),
            [],
        )

    def test_external_cdp_without_bitbrowser(self):
        self.configure("backfill", "周")
        text = self.env.read_text(encoding="utf-8-sig").replace(
            "BITE_ID=synthetic", "BROWSER_TYPE=external_cdp\nCDP_ADDRESS=127.0.0.1:9222"
        )
        self.env.write_text(text, encoding="utf-8")
        with patch.object(history, "ExternalCdpConnector") as connector:
            self.assertEqual(self.plan()[:2], ("backfill", "周"))
            connector.assert_called_once_with("127.0.0.1:9222")

    def test_worker_page_selection(self):
        page = Mock(
            url="https://datatoolcenter.invalid/",
            goto=AsyncMock(),
            wait_for_timeout=AsyncMock(),
        )
        page.locator.return_value.first.click = AsyncMock()
        context = Mock(
            new_page=AsyncMock(return_value=page), pages=[Mock(url="about:blank"), page]
        )
        engine = daily.DailyEngine("fake", ["offline.invalid"], time_type="近7天")
        engine._select_time_type = AsyncMock()
        self.assertIs(asyncio.run(engine._open_worker_page(context, 0)), page)
        engine._select_time_type.assert_awaited_once_with(page)

        engine = history.BackfillEngine("fake", ["offline.invalid"], time_type="月")
        engine._select_time_type = AsyncMock(side_effect=RuntimeError("没有月选项"))
        engine._on_new_page = Mock()
        engine._run_task_pool_session = AsyncMock()
        with self.assertLogs("BackfillEngine", level="ERROR"):
            result = asyncio.run(
                engine._run_cdp_session(
                    Mock(contexts=[context]),
                    asyncio.Queue(),
                    TaskLedger(self.root / "unused.jsonl"),
                )
            )
        engine._select_time_type.assert_awaited_once_with(page)
        self.assertEqual(result.reason, "no_workers")
        engine._run_task_pool_session.assert_not_awaited()
        context.new_page.assert_awaited_once()

    def test_dimension_buttons(self):
        page = Mock()
        buttons = page.locator.return_value
        buttons.first.wait_for = AsyncMock()
        buttons.first.click = AsyncMock()
        selected = buttons.filter.return_value
        selected.click = AsyncMock()
        for dimension in dates.TIME_TYPES:
            engine = history.BackfillEngine(
                "fake", ["offline.invalid"], time_type=dimension
            )
            selected.count = AsyncMock(return_value=1)
            asyncio.run(engine._select_time_type(page))
            pattern = buttons.filter.call_args.kwargs["has_text"]
            labels = ["月", "近30天", "日", " 周 ", "近7天", "月度", "近30天环比"]
            self.assertEqual(
                [s.strip() for s in labels if pattern.search(s)], [dimension]
            )
        self.assertEqual(selected.click.await_count, 5)
        for count in (0, 2):
            selected.count = AsyncMock(return_value=count)
            with self.assertRaises(RuntimeError):
                asyncio.run(engine._select_time_type(page))
        self.assertEqual(selected.click.await_count, 5)

    def test_date_inputs(self):
        for dimension in dates.TIME_TYPES:
            with self.subTest(dimension=dimension):
                engine = history.BackfillEngine(
                    "fake", ["offline.invalid"], time_type=dimension
                )
                page = Mock(wait_for_timeout=AsyncMock())
                start, end = AsyncMock(), AsyncMock()
                for field in (start, end):
                    field.count.return_value = 1
                engine._primary_drawer = Mock()
                engine._primary_drawer.return_value.get_by_role.side_effect = [
                    start,
                    end,
                ]
                if dimension == "周":
                    with patch.object(
                        dates, "_inject_week_date", new_callable=AsyncMock
                    ) as inject:
                        asyncio.run(
                            engine.inject_dates(page, "2026-11-30", "2026-12-06", "1")
                        )
                    self.assertEqual(
                        [(c.args[1], c.args[2]) for c in inject.await_args_list],
                        [
                            (end, "2026-12-13"),
                            (start, "2026-12-07"),
                            (start, "2026-11-30"),
                            (end, "2026-12-06"),
                        ],
                    )
                    start.fill.assert_not_called()
                else:
                    period = (
                        ("2026-12-01", "2026-12-07")
                        if dimension == "日"
                        else dates.previous_period(dimension, FixedDate.today())
                    )
                    asyncio.run(engine.inject_dates(page, *period, "1"))
                    for field, value in zip((start, end), period):
                        field.fill.assert_awaited_once_with(value)
                        field.press.assert_awaited_once_with("Enter")

    def test_retry_queue_and_ledger(self):
        async def run_pool(core):
            engine = core("fake", ["offline.invalid"], time_type="近30天")
            if core is daily.DailyEngine:
                tasks = engine.build_daily_tasks([{"card_id": 1}, {"card_id": 2}])
            else:
                tasks = engine.build_tasks(
                    [
                        {"card": n, "start": "2026-11-30", "end": "2026-11-30"}
                        for n in (1, 2)
                    ]
                )
            ledger = TaskLedger(self.root / "attempts.jsonl")
            await ledger.reset()
            # 卡 1 一直失败，卡 2 首次成功。失败任务应进入队尾，不能挤占卡 2。
            engine.execute_task = AsyncMock(
                side_effect=[False, True, False, False, False, False]
            )
            pages = [Mock(url="https://offline.invalid/")]
            if core is daily.DailyEngine:
                await engine._run_daily_task_pool(tasks, pages, ledger)
            else:
                queue = asyncio.Queue()
                for task in tasks:
                    queue.put_nowait(task)
                control = history.CdpSessionControl(deadline=time.monotonic() + 10)
                await engine._run_task_pool_session(pages, queue, ledger, control)
            self.assertEqual(engine.execute_task.await_count, 6)
            records = await ledger.load()
            self.assertEqual(
                [(r["card"], r["attempt"]) for r in records],
                [(1, 1), (2, 1), (1, 2), (1, 3), (1, 4), (1, 5)],
            )
            self.assertEqual(sum(r["success"] for r in records), 1)
            self.assertEqual((await ledger.summary(2))["final_failed"], 1)
            for record in records:
                self.assertEqual(
                    record["task_id"], tasks[record["card"] - 1]["task_id"]
                )
                self.assertEqual(record["start"], "2026-11-30")
                self.assertEqual(record["end"], "2026-11-30")

        for core in (daily.DailyEngine, history.BackfillEngine):
            with self.subTest(core=core), self.assertLogs("BackfillEngine"):
                asyncio.run(asyncio.wait_for(run_pool(core), timeout=5))


@unittest.skipUnless(os.name == "nt", "requires Windows cmd and directory junctions")
class DistributionTests(unittest.TestCase):
    def test_sync_collector_two_roots(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        script = "sync_collector.bat"
        (root / script).write_bytes(Path(__file__).with_name(script).read_bytes())
        (root / "_release").mkdir()
        (root / "_release/collector.exe").write_bytes(b"offline fixture")
        valid = ("dailyfill/dailyfill_by_week/team A", "backfill/nested/team A")
        ignored = (
            "dailyfill_by_week/old",
            "dailyfill/_release/skip",
            "backfill/tmp/skip",
            "backfill/.cache/skip",
            "other/external",
            "dailyfill",
        )
        for name in (*valid, *ignored):
            directory = root / name
            directory.mkdir(parents=True, exist_ok=True)
            (directory / ".env").write_bytes(b"RUN_MODE=dailyfill")
            (directory / "collector.exe").write_bytes(b"old")

        def run(*args):
            result = subprocess.run(
                [os.environ["COMSPEC"], "/d", "/c", *args],
                cwd=root,
                input=b"\r\n",
                capture_output=True,
                timeout=40,
                check=False,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            return result.stdout

        link = root / "dailyfill/redirect"
        run("mklink", "/J", str(link), str(root / "other"))
        try:
            output = run(script)
            self.assertIn(b"Updated 2, failed 0", output)
            self.assertEqual(
                set(notify.client_files(root)), {root / n / ".env" for n in valid}
            )
            for name in (*valid, *ignored):
                expected = b"offline fixture" if name in valid else b"old"
                self.assertEqual((root / name / "collector.exe").read_bytes(), expected)
                self.assertEqual(
                    (root / name / ".env").read_bytes(), b"RUN_MODE=dailyfill"
                )
        finally:
            link.rmdir()


if __name__ == "__main__":
    unittest.main()
