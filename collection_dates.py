"""两种采集模式共用的日历规则和周控件。普通输入框沿用引擎的注入逻辑。"""

from __future__ import annotations

import logging
from datetime import date, timedelta
from typing import Any, TYPE_CHECKING

if TYPE_CHECKING:
    from playwright.async_api import Locator, Page

logger = logging.getLogger("BackfillEngine")
TIME_TYPES = ("日", "周", "近7天", "近30天", "月")


def _previous_bounds(time_type: str, before: date) -> tuple[date, date]:
    """返回 before 所在周期之前的一个完整自然周期。"""
    if time_type in ("周", "近7天"):
        end = before - timedelta(days=before.weekday() + 1)
        return end - timedelta(days=6), end
    if time_type in ("月", "近30天"):
        end = before.replace(day=1) - timedelta(days=1)
        return end.replace(day=1), end
    raise ValueError("该时间维度没有自然周期")


def _inputs(time_type: str, start: date, end: date) -> tuple[str, str]:
    # 月控件用月初代表整月。日常滚动维度只传同一个周期末锚点。
    if time_type == "月":
        end = start
    elif time_type in ("近7天", "近30天"):
        start = end
    return start.isoformat(), end.isoformat()


def previous_period(time_type: str, today: date) -> tuple[str, str]:
    return _inputs(time_type, *_previous_bounds(time_type, today))


def daily_target(
    task: dict, dimension: str, today: date, target: str | None, offset: int
) -> tuple[str, str, str]:
    """采集和巡检采用相同的日常日期与账本 ID。"""
    card = int(task["card_id"])
    if card <= 0:
        raise ValueError("card_id 必须大于 0")
    if dimension == "日":
        start = task.get("date") or target
        if start:
            date.fromisoformat(start)
        else:
            if task.get("target_date_offset_days") is not None:
                offset = int(task["target_date_offset_days"])
            if offset < 0:
                raise ValueError("日期偏移不能小于 0")
            start = (today - timedelta(days=offset)).isoformat()
        end = start
    else:
        start, end = previous_period(dimension, today)
    suffix = start
    if dimension == "周":
        suffix = f"week_{start}_{end}"
    elif dimension == "月":
        suffix = f"month_{start}"
    return f"card-{card}_{suffix}", start, end


def backfill_periods(
    time_type: str, start: date, end: date, today: date
) -> list[tuple[str, str]]:
    """历史滚动维度逐日取锚点，周月只取完整周期，均由近到远。"""
    if start > end:
        raise ValueError("补采开始日期不能晚于结束日期")
    if time_type in ("近7天", "近30天"):
        # 选定范围只决定锚点，窗口由平台向前计算。
        anchors = (
            (end - timedelta(days=i)).isoformat() for i in range((end - start).days + 1)
        )
        return [(day, day) for day in anchors]

    before = today if end >= today else end + timedelta(days=1)
    result = []
    while before > start:
        first, last = _previous_bounds(time_type, before)
        if first < start:
            break
        result.append(_inputs(time_type, first, last))
        before = first
    return result


INJECT_WEEK_DATE_JS = r"""async (input, dateText) => {
    // 共享根 DOM 的关联实例可能是 ElInput，也可能已是 ElDatePicker。
    const entry = input.closest('.el-date-editor')?.__vue__;
    let vm = entry;
    while (vm && (vm.$options?.name !== 'ElDatePicker' || vm.type !== 'week')) {
        vm = vm.$parent;
    }
    if (!vm) {
        const entryName = entry?.$options?.name || entry?.$options?._componentTag || '无';
        throw new Error(`未找到当前输入框对应的 ElDatePicker 周组件（入口=${entryName}，type=${entry?.type || '无'}）`);
    }
    if (vm.pickerDisabled || vm.readonly) {
        throw new Error('周日期组件当前不可修改');
    }
    for (const name of ['isValidValue', 'emitInput', 'emitChange', '$nextTick']) {
        if (typeof vm[name] !== 'function') {
            throw new Error(`周日期组件缺少方法：${name}`);
        }
    }

    const [year, month, day] = dateText.split('-').map(Number);
    const target = new Date(year, month - 1, day);
    if (Number.isNaN(target.getTime()) || target.getFullYear() !== year ||
        target.getMonth() !== month - 1 || target.getDate() !== day) {
        throw new Error(`目标日期不存在：${dateText}`);
    }
    if (!vm.isValidValue(target)) {
        throw new Error(`目标日期不符合组件可选规则：${dateText}`);
    }

    // 周组件可能回传同周的代表日期；按周一归属校验，不自算显示周编号。
    const mondayTime = value => {
        const monday = new Date(value.getFullYear(), value.getMonth(), value.getDate());
        monday.setDate(monday.getDate() - (monday.getDay() + 6) % 7);
        return monday.getTime();
    };
    const checkValue = () => {
        const value = vm.parsedValue;
        if (!(value instanceof Date) || Number.isNaN(value.getTime()) ||
            mondayTime(value) !== mondayTime(target)) {
            throw new Error(`周日期绑定未落在目标周内：${dateText}`);
        }
        const display = vm.displayValue;
        if (typeof display !== 'string' || !/^\d{4}\s*第\s*\d{1,2}\s*周$/.test(display.trim())) {
            throw new Error(`周日期显示异常：${String(display)}`);
        }
        return {
            boundDate: [value.getFullYear(), value.getMonth() + 1, value.getDate()],
            displayValue: display
        };
    };

    vm.userInput = null;
    vm.emitInput(target);
    await vm.$nextTick();
    checkValue();
    vm.emitChange(vm.value);
    await vm.$nextTick();
    return checkValue();
}"""


async def _inject_week_date(
    engine,
    input_locator: Locator,
    target_date: str,
    worker_id: str,
    field_name: str,
) -> dict[str, Any]:
    """调用已验证的组件事件链，并复用父类的页面操作硬超时。"""
    # 保留周一/周日边界：两端可选范围按实际日期联动，不能都改成周一。
    normalized_date = date.fromisoformat(target_date).isoformat()
    await input_locator.wait_for(state="visible", timeout=30000)
    result = await engine._await_page_operation(
        input_locator.evaluate(INJECT_WEEK_DATE_JS, normalized_date),
        worker_id,
        f"注入{field_name}周日期 {target_date}",
    )
    logger.info(
        "Worker-%s %s日期 %s → %s，组件绑定日期=%s",
        worker_id,
        field_name,
        normalized_date,
        result["displayValue"],
        result["boundDate"],
    )
    return result


async def _initialize_week_range(
    engine,
    start_input: Locator,
    end_input: Locator,
    worker_id: str,
) -> None:
    """以最晚可用完整周初始化区间：先放宽结束边界，再设置开始边界。

    初始化日期独立于采集目标；调用方随后仍须完整设置目标开始、结束日期。
    即使初始化跨周发生变化，最终目标仍使用任务中已经确定的区间。
    """
    init_start, init_end = previous_period("周", date.today())
    logger.info(
        "Worker-%s 初始化周区间：%s 至 %s，先结束、后开始",
        worker_id,
        init_start,
        init_end,
    )
    await _inject_week_date(engine, end_input, init_end, worker_id, "结束")
    await _inject_week_date(engine, start_input, init_start, worker_id, "开始")


async def inject_week_dates(
    engine,
    page: Page,
    start_date: str,
    end_date: str,
    worker_id: str,
) -> None:
    """统一执行区间初始化和目标注入；目标由调用方提供，与采集模式无关。"""
    logger.info(
        "Worker-%s 开始注入周采集区间：%s 至 %s",
        worker_id,
        start_date,
        end_date,
    )
    try:
        monday = date.fromisoformat(start_date)
        sunday = date.fromisoformat(end_date)
        if monday.weekday() != 0 or sunday.weekday() != 6 or monday > sunday:
            raise ValueError("目标周区间必须从周一开始、周日结束，且开始不晚于结束")

        primary_drawer = engine._primary_drawer(page)
        start_input = primary_drawer.get_by_role("textbox", name="开始", exact=False)
        end_input = primary_drawer.get_by_role("textbox", name="结束", exact=False)
        for field_name, input_locator in (
            ("开始", start_input),
            ("结束", end_input),
        ):
            count = await engine._await_page_operation(
                input_locator.count(), worker_id, f"查询{field_name}日期输入框数量"
            )
            if count != 1:
                raise RuntimeError(
                    f"预期找到 1 个{field_name}日期输入框，实际 {count} 个"
                )

        await _initialize_week_range(engine, start_input, end_input, worker_id)

        logger.info("Worker-%s 初始化完成，按先开始、后结束设置目标区间", worker_id)
        await _inject_week_date(engine, start_input, start_date, worker_id, "开始")
        await _inject_week_date(engine, end_input, end_date, worker_id, "结束")
    except Exception:
        logger.exception("Worker-%s 周日期注入失败", worker_id)
        raise
