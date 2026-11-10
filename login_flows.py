#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Daily 登录流程：保存各认证模式完整、可独立阅读的页面操作。"""

from __future__ import annotations

import asyncio
import logging
import pickle
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Awaitable, Callable, Dict, List, Optional, Sequence
from urllib.parse import urlparse

from playwright.async_api import (
    BrowserContext,
    Page,
    TimeoutError as PlaywrightTimeoutError,
)

from slider_motion_tools import generate_drag_trajectory


logger = logging.getLogger("BackfillEngine")


@dataclass(frozen=True)
class LoginRuntime:
    """具体登录流程运行时需要的外部资源。"""

    context: BrowserContext
    bite_id: str
    cookie_dir: Path
    cleared_cookie_domains: set[str] = field(default_factory=set)


LoginFlow = Callable[[LoginRuntime, Dict[str, Any]], Awaitable[bool]]


def _is_login_page(url: str, platform: Dict[str, Any]) -> bool:
    normalized_url = url.lower()
    markers = platform.get("login_url_markers", ["/login"])
    return any(str(marker).lower() in normalized_url for marker in markers)


def _business_url_marker(home_url: str) -> str:
    """生成不含协议和查询参数的业务页 URL 标记。"""
    parsed = urlparse(home_url)
    return f"{parsed.netloc}{parsed.path}".lower()


def _cookie_candidates(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> List[Path]:
    file_prefix = platform.get("file_prefix")
    candidates = [
        runtime.cookie_dir / f"{runtime.bite_id}.pkl",
        runtime.cookie_dir / "cookies_latest.pkl",
    ]
    if file_prefix:
        candidates.extend(
            [
                runtime.cookie_dir / f"{file_prefix}_{runtime.bite_id}.pkl",
                runtime.cookie_dir / f"{file_prefix}_latest.pkl",
            ]
        )
    return candidates


def _load_platform_cookies(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> Optional[List[Dict[str, Any]]]:
    platform_name = platform["name"]
    cookie_key = platform.get("cookie_key", platform_name)

    for cookie_file in _cookie_candidates(runtime, platform):
        if not cookie_file.exists():
            continue
        try:
            with cookie_file.open("rb") as file_handle:
                cookie_data = pickle.load(file_handle)
        except Exception as error:
            logger.warning(f"Cookie 文件无法读取 {cookie_file.name}: {error}")
            continue

        if isinstance(cookie_data, dict):
            cookies = cookie_data.get(cookie_key)
        elif isinstance(cookie_data, list):
            cookies = cookie_data
        else:
            cookies = None

        if isinstance(cookies, list) and cookies:
            logger.info(
                f"✓ 已为 {platform_name} 加载 Cookie 文件 "
                f"{cookie_file.name}（{len(cookies)} 条）。"
            )
            return cookies

        logger.warning(
            f"Cookie 文件 {cookie_file.name} 中没有 {cookie_key} 的有效数据。"
        )

    logger.error(
        f"未找到 {platform_name} 的有效 Cookie；已检查目录: {runtime.cookie_dir}"
    )
    return None


def _format_cookie(
    cookie: Dict[str, Any],
    home_url: str,
) -> Optional[Dict[str, Any]]:
    if "name" not in cookie or "value" not in cookie:
        return None

    formatted: Dict[str, Any] = {
        "name": str(cookie["name"]),
        "value": str(cookie["value"]),
    }

    domain = cookie.get("domain")
    if domain:
        formatted["domain"] = str(domain)
        formatted["path"] = str(cookie.get("path", "/"))
    else:
        parsed = urlparse(home_url)
        formatted["url"] = f"{parsed.scheme}://{parsed.netloc}"

    if "secure" in cookie:
        formatted["secure"] = bool(cookie["secure"])
    if "httpOnly" in cookie:
        formatted["httpOnly"] = bool(cookie["httpOnly"])

    same_site = cookie.get("sameSite")
    same_site_map = {
        "strict": "Strict",
        "lax": "Lax",
        "none": "None",
        "no_restriction": "None",
    }
    if isinstance(same_site, str):
        normalized_same_site = same_site_map.get(same_site.lower())
        if normalized_same_site:
            formatted["sameSite"] = normalized_same_site

    expires = cookie.get("expires", cookie.get("expiry"))
    if isinstance(expires, (int, float)) and expires > 0:
        formatted["expires"] = float(expires)

    return formatted


async def _apply_cookies(
    context: BrowserContext,
    cookies: Sequence[Dict[str, Any]],
) -> int:
    """逐条注入，避免一个损坏 Cookie 让整批有效 Cookie 一起失败。"""
    success_count = 0
    for cookie in cookies:
        try:
            await context.add_cookies([cookie])
            success_count += 1
        except Exception as error:
            logger.debug(
                f"跳过无法注入的 Cookie {cookie.get('name', 'unknown')}: {error}"
            )
    return success_count


def _prepare_cookies(
    cookies: Sequence[Dict[str, Any]],
    home_url: str,
) -> List[Dict[str, Any]]:
    """在清理旧 Cookie 前完成格式转换，避免无有效数据时破坏现有状态。"""
    prepared: List[Dict[str, Any]] = []
    for raw_cookie in cookies:
        formatted_cookie = _format_cookie(raw_cookie, home_url)
        if formatted_cookie is not None:
            prepared.append(formatted_cookie)
    return prepared


def _cookie_domains(
    cookies: Sequence[Dict[str, Any]],
) -> set[str]:
    """提取注入 Cookie 涉及的精确 domain；URL 型 Cookie 使用其主机名。"""
    domains: set[str] = set()
    for cookie in cookies:
        domain = str(cookie.get("domain", "")).strip()
        if domain:
            domains.add(domain)
            continue

        cookie_url = str(cookie.get("url", "")).strip()
        if cookie_url:
            hostname = urlparse(cookie_url).hostname
            if hostname:
                domains.add(hostname)
    return domains


async def _clear_cookie_domains_once(
    runtime: LoginRuntime,
    platform_name: str,
    domains: set[str],
) -> None:
    """同一次登录预检中，每个精确 domain 最多清理一次。"""
    for domain in sorted(domains):
        if domain in runtime.cleared_cookie_domains:
            logger.info(
                f"{platform_name} Cookie domain 本轮已经清理，跳过重复操作: {domain}"
            )
            continue

        logger.info(f"正在清理 {platform_name} 旧 Cookie domain: {domain}")
        await runtime.context.clear_cookies(domain=domain)
        runtime.cleared_cookie_domains.add(domain)


async def _goto_home(page: Page, home_url: str) -> None:
    try:
        await page.goto(home_url, wait_until="domcontentloaded", timeout=30000)
    except PlaywrightTimeoutError:
        logger.warning(f"访问平台主页等待超时，将根据当前 URL 继续判断: {home_url}")
    await page.wait_for_timeout(2000)


async def login_with_pkl_cookie(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """通过 pkl Cookie 重建并验证一个平台的登录态。"""
    platform_name = platform["name"]
    home_url = platform["home_url"]
    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始重建 {platform_name} 登录态: {home_url}")
        await _goto_home(page, home_url)
        initial_url = page.url
        is_login_page = _is_login_page(initial_url, platform)

        if not is_login_page and not platform.get("cookie_enabled", True):
            logger.info(f"✓ {platform_name} 当前登录状态正常，最终 URL: {initial_url}")
            succeeded = True
            return True

        if is_login_page:
            logger.info(
                f"{platform_name} 已进入登录页面，准备注入 pkl Cookie: {initial_url}"
            )
        else:
            logger.info(
                f"{platform_name} 当前未进入登录页，仍将按 pkl Cookie "
                f"重建登录态，当前 URL: {initial_url}"
            )

        if not platform.get("cookie_enabled", True):
            logger.warning(
                f"{platform_name} 未启用 pkl Cookie 恢复；登录页将保留供人工处理。"
            )
            return False

        cookies = _load_platform_cookies(runtime, platform)
        if not cookies:
            return False

        prepared_cookies = _prepare_cookies(cookies, home_url)
        if not prepared_cookies:
            logger.error(f"{platform_name} pkl 中没有可注入的有效 Cookie。")
            return False
        if len(prepared_cookies) != len(cookies):
            logger.warning(
                f"{platform_name} pkl 中有 "
                f"{len(cookies) - len(prepared_cookies)} 条 Cookie 缺少必要字段，"
                "已在清理旧状态前跳过。"
            )

        cookie_domains = _cookie_domains(prepared_cookies)
        if not cookie_domains:
            logger.error(f"{platform_name} pkl 中无法确定任何 Cookie domain。")
            return False

        await _clear_cookie_domains_once(
            runtime,
            platform_name,
            cookie_domains,
        )

        success_count = await _apply_cookies(
            runtime.context,
            prepared_cookies,
        )
        logger.info(
            f"已向浏览器上下文注入 {platform_name} Cookie: "
            f"{success_count}/{len(prepared_cookies)}"
        )
        if success_count == 0:
            return False

        await _goto_home(page, home_url)
        if _is_login_page(page.url, platform):
            logger.error(
                f"{platform_name} 注入 Cookie 后仍处于登录页面，"
                f"最终 URL: {page.url}；保留页面供人工处理。"
            )
            return False

        logger.info(f"✓ {platform_name} Cookie 重建并验证成功，最终 URL: {page.url}")
        succeeded = True
        return True
    except Exception as error:
        logger.error(
            f"{platform_name} 登录预检发生异常，保留当前页面供人工处理: {error}"
        )
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_1688(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """沿用现有策略：有登录按钮就点击，没有则视为已登录。"""
    platform_name = platform["name"]
    home_url = platform["home_url"]
    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始检查 {platform_name} 登录状态: {home_url}")
        await _goto_home(page, home_url)
        login_button = page.locator("xpath=//*[@id='login-form']/div[6]/button")

        try:
            await login_button.wait_for(state="visible", timeout=10000)
        except PlaywrightTimeoutError:
            logger.info(
                f"✓ {platform_name} 未出现登录按钮，当前登录状态正常，"
                f"最终 URL: {page.url}"
            )
            succeeded = True
            return True

        logger.info(f"{platform_name} 检测到登录按钮，正在点击登录。")
        await login_button.click(timeout=10000)
        await page.wait_for_timeout(4000)

        success_locator = page.locator(
            "xpath=//*[@id='app']/div/div[1]/div/div/div/div[1]/ul/li[10]/a/span"
        )
        await success_locator.wait_for(state="visible", timeout=10000)
        logger.info(f"✓ {platform_name} 按钮登录成功，最终 URL: {page.url}")
        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 按钮登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_tmall_supermarket(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """使用平台 auth_params 中的帐密主动登录天猫超市后台。"""
    platform_name = platform["name"]
    login_url = (
        "https://web.txcs.tmall.com/login?"
        "from=https%3A%2F%2Fweb.txcs.tmall.com%2Fpages%2Fchaoshi%2F"
        "merchandise_sc_item_list_rex%3FfromSC%3D1"
    )
    home_url = platform["home_url"]
    success_url_marker = _business_url_marker(home_url)
    auth_params = platform.get("auth_params")
    if not isinstance(auth_params, dict):
        logger.error(f"{platform_name} 缺少有效的 auth_params 配置。")
        return False

    username = auth_params.get("username")
    password = auth_params.get("password")
    if not isinstance(username, str) or not username.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 username。")
        return False
    if not isinstance(password, str) or not password:
        logger.error(f"{platform_name} auth_params 缺少有效的 password。")
        return False

    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始主动登录 {platform_name}: {login_url}")
        try:
            await page.goto(
                login_url,
                wait_until="domcontentloaded",
                timeout=30000,
            )
        except PlaywrightTimeoutError:
            logger.warning(
                f"访问 {platform_name} 登录页等待超时，将根据当前页面继续判断。"
            )
        await page.wait_for_timeout(2000)

        if success_url_marker in page.url.lower():
            logger.info(f"✓ {platform_name} 已直接进入目标业务页，最终 URL: {page.url}")
            succeeded = True
            return True

        login_frame = page.frame_locator("iframe#alibaba-login-box")
        username_input = login_frame.locator("#fm-login-id")
        password_input = login_frame.locator("#fm-login-password")
        try:
            await username_input.fill(username, timeout=10000)
            await password_input.fill(password, timeout=10000)
        except Exception as error:
            raise RuntimeError(f"{platform_name} 登录帐密填写失败") from error

        login_button = login_frame.get_by_role(
            "button",
            name="登录",
            exact=True,
        )
        await login_button.click(timeout=10000)
        slider_frame = login_frame.frame_locator("iframe#baxia-dialog-content")
        slider_button = slider_frame.get_by_role("button", name="滑块", exact=True)
        try:
            await slider_button.wait_for(state="visible", timeout=10000)
        except PlaywrightTimeoutError:
            logger.info(f"{platform_name} 登录后 10 秒内未出现滑块，继续登录流程。")
        else:
            sliding_region = slider_frame.locator("span.nc-lang-cnt")
            await sliding_region.wait_for(state="visible", timeout=10000)
            await slider_button.scroll_into_view_if_needed(timeout=10000)
            slider_box = await slider_button.bounding_box()
            region_box = await sliding_region.bounding_box()
            if slider_box is None or region_box is None:
                raise RuntimeError(f"{platform_name} 无法读取滑块或滑动区域的位置")

            start_x = slider_box["x"] + slider_box["width"] / 2
            start_y = slider_box["y"] + slider_box["height"] / 2
            end_x = region_box["x"] + region_box["width"] - slider_box["width"] / 2
            distance_x = end_x - start_x
            if distance_x <= 0:
                raise RuntimeError(f"{platform_name} 滑块可拖动距离无效: {distance_x}")

            trajectory = generate_drag_trajectory(distance_x)
            logger.info(
                f"{platform_name} 检测到登录滑块，开始拖动 {distance_x:.2f} CSS 像素。"
            )
            await page.mouse.move(start_x, start_y)
            await page.mouse.down()
            try:
                loop = asyncio.get_running_loop()
                started_at = loop.time()
                for point in trajectory[1:]:
                    remaining_seconds = started_at + point.elapsed_seconds - loop.time()
                    if remaining_seconds > 0:
                        await asyncio.sleep(remaining_seconds)
                    await page.mouse.move(start_x + point.x, start_y + point.y)
            finally:
                await page.mouse.up()
            logger.info(f"{platform_name} 登录滑块拖动完成，继续登录流程。")

        await page.wait_for_timeout(3000)

        merchant_frame = page.frame_locator("iframe").nth(2)
        enter_merchant_button = merchant_frame.get_by_role(
            "button",
            name="进入商家",
            exact=True,
        )
        await enter_merchant_button.click(timeout=10000)
        await page.wait_for_url(
            lambda url: success_url_marker in str(url).lower(),
            timeout=30000,
        )

        logger.info(f"✓ {platform_name} 主动登录成功，最终 URL: {page.url}")
        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 主动登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_qianniu_workbench(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """使用平台 auth_params 中的帐密主动登录千牛工作台。"""
    platform_name = platform["name"]
    login_url = (
        "https://loginmyseller.taobao.com/?from=&f=top&style=&sub=true&"
        "redirect_url=https%3A%2F%2Fmyseller.taobao.com%2Fhome.htm%2F"
        "QnworkbenchHome%2F"
    )
    home_url = platform["home_url"]
    success_url_marker = _business_url_marker(home_url)
    auth_params = platform.get("auth_params")
    if not isinstance(auth_params, dict):
        logger.error(f"{platform_name} 缺少有效的 auth_params 配置。")
        return False

    username = auth_params.get("username")
    password = auth_params.get("password")
    if not isinstance(username, str) or not username.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 username。")
        return False
    if not isinstance(password, str) or not password:
        logger.error(f"{platform_name} auth_params 缺少有效的 password。")
        return False

    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始主动登录 {platform_name}: {login_url}")
        try:
            await page.goto(
                login_url,
                wait_until="domcontentloaded",
                timeout=30000,
            )
        except PlaywrightTimeoutError:
            logger.warning(
                f"访问 {platform_name} 登录页等待超时，将根据当前页面继续判断。"
            )
        await page.wait_for_timeout(3000)

        if success_url_marker in page.url.lower():
            logger.info(
                f"✓ {platform_name} 已直接进入天猫商家中心，最终 URL: {page.url}"
            )
            succeeded = True
            return True

        login_frame = page.frame_locator("iframe#alibaba-login-box")
        username_input = login_frame.locator("#fm-login-id")
        password_input = login_frame.locator("#fm-login-password")
        try:
            await username_input.fill(username, timeout=10000)
            await password_input.fill(password, timeout=10000)
        except Exception as error:
            raise RuntimeError(f"{platform_name} 登录帐密填写失败") from error

        login_button = login_frame.get_by_role(
            "button",
            name="登录",
            exact=True,
        )
        await login_button.click(timeout=10000)
        slider_frame = login_frame.frame_locator("iframe#baxia-dialog-content")
        slider_button = slider_frame.get_by_role("button", name="滑块", exact=True)
        try:
            await slider_button.wait_for(state="visible", timeout=10000)
        except PlaywrightTimeoutError:
            logger.info(f"{platform_name} 登录后 10 秒内未出现滑块，继续检查登录结果。")
        else:
            sliding_region = slider_frame.locator("span.nc-lang-cnt")
            await sliding_region.wait_for(state="visible", timeout=10000)
            await slider_button.scroll_into_view_if_needed(timeout=10000)
            slider_box = await slider_button.bounding_box()
            region_box = await sliding_region.bounding_box()
            if slider_box is None or region_box is None:
                raise RuntimeError(f"{platform_name} 无法读取滑块或滑动区域的位置")

            start_x = slider_box["x"] + slider_box["width"] / 2
            start_y = slider_box["y"] + slider_box["height"] / 2
            end_x = region_box["x"] + region_box["width"] - slider_box["width"] / 2
            distance_x = end_x - start_x
            if distance_x <= 0:
                raise RuntimeError(f"{platform_name} 滑块可拖动距离无效: {distance_x}")

            trajectory = generate_drag_trajectory(distance_x)
            logger.info(
                f"{platform_name} 检测到登录滑块，开始拖动 {distance_x:.2f} CSS 像素。"
            )
            await page.mouse.move(start_x, start_y)
            await page.mouse.down()
            try:
                loop = asyncio.get_running_loop()
                started_at = loop.time()
                for point in trajectory[1:]:
                    remaining_seconds = started_at + point.elapsed_seconds - loop.time()
                    if remaining_seconds > 0:
                        await asyncio.sleep(remaining_seconds)
                    await page.mouse.move(start_x + point.x, start_y + point.y)
            finally:
                await page.mouse.up()
            logger.info(f"{platform_name} 登录滑块拖动完成，等待成功 URL。")

        await page.wait_for_url(
            lambda url: success_url_marker in str(url).lower(),
            timeout=30000,
        )
        await page.wait_for_load_state("domcontentloaded", timeout=30000)

        logger.info(f"✓ {platform_name} 主动登录成功，最终 URL: {page.url}")
        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 主动登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_dou_shop(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """主动登录抖店、选择目标店铺并准备后续业务页面。"""
    platform_name = platform["name"]
    login_url = "https://fxg.jinritemai.com/login/common?from=buyin"
    login_success_url_marker = "/ffa/mshop/homepage/index"
    captcha_selector = "div.vc-captcha-verify-visibility"
    home_url = platform["home_url"]
    auth_params = platform.get("auth_params")
    if not isinstance(auth_params, dict):
        logger.error(f"{platform_name} 缺少有效的 auth_params 配置。")
        return False

    username = auth_params.get("username")
    password = auth_params.get("password")
    shop_name = auth_params.get("shop_name")
    if not isinstance(username, str) or not username.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 username。")
        return False
    if not isinstance(password, str) or not password:
        logger.error(f"{platform_name} auth_params 缺少有效的 password。")
        return False
    if not isinstance(shop_name, str) or not shop_name.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 shop_name。")
        return False

    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始主动登录 {platform_name}: {login_url}")
        try:
            await page.goto(
                login_url,
                wait_until="domcontentloaded",
                timeout=30000,
            )
        except PlaywrightTimeoutError:
            logger.warning(
                f"访问 {platform_name} 登录页等待超时，将根据当前页面继续判断。"
            )
        try:
            await page.wait_for_url(
                lambda url: login_success_url_marker in str(url),
                timeout=10000,
            )
        except PlaywrightTimeoutError:
            # 10 秒内未跳转到业务首页，按尚未登录继续处理。
            pass

        if login_success_url_marker in page.url:
            logger.info(f"✓ {platform_name} 当前会话已经登录: {page.url}")
        else:
            # 会话未登录时直接执行邮箱登录，不提前查找店铺容器。
            mail_login = page.get_by_text("邮箱登录", exact=True)
            await mail_login.click(timeout=30000)

            username_input = page.locator("input.ace-input").nth(0)
            password_input = page.locator("input.ace-input").nth(1)
            try:
                await username_input.fill(username, timeout=10000)
                await password_input.fill(password, timeout=10000)
            except Exception as error:
                raise RuntimeError(f"{platform_name} 登录帐密填写失败") from error

            agreement = page.locator("input.auxo-checkbox-input")
            await agreement.check(timeout=10000)

            # 当前页面勾选协议后会自动提交；如页面行为变化，可启用以下两行。
            # login_button = page.get_by_role("button", name="登录", exact=True)
            # await login_button.click(timeout=10000)

            await page.wait_for_timeout(2000)

            loop = asyncio.get_running_loop()
            deadline = loop.time() + 30
            target_shop = page.get_by_text(shop_name, exact=True)
            while loop.time() < deadline:
                if login_success_url_marker in page.url:
                    break

                sliders = page.locator(captcha_selector)
                slider_visible = False
                for index in range(await sliders.count()):
                    if await sliders.nth(index).is_visible():
                        slider_visible = True
                        break
                if slider_visible:
                    logger.error(
                        f"{platform_name} 检测到登录滑块，"
                        "当前版本暂不处理，本轮登录预检失败。"
                    )
                    return False

                if await target_shop.is_visible():
                    break

                await page.wait_for_timeout(500)
            else:
                raise PlaywrightTimeoutError(f"等待 {platform_name} 登录结果超过 30 秒")

            if login_success_url_marker not in page.url:
                logger.info(f"正在选择目标店铺: {shop_name}")
                await target_shop.click(timeout=30000)
                await page.wait_for_url(
                    lambda url: login_success_url_marker in str(url),
                    timeout=30000,
                )
                await page.wait_for_timeout(2000)
                logger.info(f"✓ 已选择店铺 [{shop_name}]，当前页面: {page.url}")
            else:
                logger.info(f"✓ {platform_name} 主动登录完成: {page.url}")

        logger.info(f"正在打开 {platform_name} 业务页: {home_url}")
        await page.goto(
            home_url,
            wait_until="domcontentloaded",
            timeout=30000,
        )
        await page.wait_for_timeout(3000)
        await page.reload(wait_until="domcontentloaded", timeout=30000)
        await page.wait_for_timeout(10000)

        logger.info(f"✓ {platform_name} 业务页登录态准备完成: {page.url}")
        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 主动登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_kuaishou_xiaodian(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """主动登录快手小店并选择目标店铺。"""
    platform_name = platform["name"]
    login_url = (
        "https://login.kwaixiaodian.com/?biz=zone&redirect_url="
        "https%3A%2F%2Fs.kwaixiaodian.com%2Fzone%2Fgoods%2Fmanage%2F"
        "comment%2Flist%3FfromSC%3D1"
    )
    home_url = platform["home_url"]
    success_url_marker = _business_url_marker(home_url)
    auth_params = platform.get("auth_params")
    if not isinstance(auth_params, dict):
        logger.error(f"{platform_name} 缺少有效的 auth_params 配置。")
        return False

    username = auth_params.get("username")
    password = auth_params.get("password")
    shop_name = auth_params.get("shop_name")
    if not isinstance(username, str) or not username.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 username。")
        return False
    if not isinstance(password, str) or not password:
        logger.error(f"{platform_name} auth_params 缺少有效的 password。")
        return False
    if not isinstance(shop_name, str) or not shop_name.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 shop_name。")
        return False

    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始主动登录 {platform_name}: {login_url}")
        try:
            await page.goto(
                login_url,
                wait_until="domcontentloaded",
                timeout=30000,
            )
        except PlaywrightTimeoutError:
            logger.warning(
                f"访问 {platform_name} 登录页等待超时，将根据当前页面继续判断。"
            )

        if success_url_marker in page.url.lower():
            logger.info(f"✓ {platform_name} 当前会话已经登录: {page.url}")
        else:
            username_input = page.get_by_role(
                "textbox",
                name="请输入手机号",
                exact=True,
            )
            password_input = page.get_by_role(
                "textbox",
                name="请输入密码",
                exact=True,
            )
            try:
                await username_input.fill(username, timeout=10000)
                await password_input.fill(password, timeout=10000)
            except Exception as error:
                raise RuntimeError(f"{platform_name} 登录帐密填写失败") from error

            login_button = page.get_by_role(
                "button",
                name="快手商家账号登录",
                exact=True,
            )
            await login_button.click(timeout=10000)
            await page.wait_for_timeout(3000)

            if success_url_marker not in page.url.lower():
                target_shop = page.get_by_text(shop_name, exact=True)
                logger.info(f"正在选择目标店铺: {shop_name}")
                await target_shop.click(timeout=30000)
                await page.wait_for_url(
                    lambda url: success_url_marker in str(url).lower(),
                    timeout=30000,
                )

            logger.info(f"✓ {platform_name} 主动登录成功，最终 URL: {page.url}")

        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 主动登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_pdd(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """主动尝试登录拼多多商家后台，未完成时保留页面供人工处理。"""
    platform_name = platform["name"]
    home_url = platform["home_url"]
    success_url_marker = _business_url_marker(home_url)
    auth_params = platform.get("auth_params")
    if not isinstance(auth_params, dict):
        logger.error(f"{platform_name} 缺少有效的 auth_params 配置。")
        return False

    username = auth_params.get("username")
    password = auth_params.get("password")
    if not isinstance(username, str) or not username.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 username。")
        return False
    if not isinstance(password, str) or not password:
        logger.error(f"{platform_name} auth_params 缺少有效的 password。")
        return False

    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始检查 {platform_name} 登录状态: {home_url}")
        try:
            await page.goto(
                home_url,
                wait_until="domcontentloaded",
                timeout=30000,
            )
        except PlaywrightTimeoutError:
            logger.warning(
                f"访问 {platform_name} 商家后台等待超时，将根据当前 URL 继续判断。"
            )
        await page.wait_for_timeout(3000)

        if success_url_marker in page.url.lower():
            logger.info(f"✓ {platform_name} 登录状态正常，当前 URL: {page.url}")
            succeeded = True
            return True

        logger.info(f"{platform_name} 当前未登录，开始主动登录流程。")

        switch_login = page.get_by_text("账号登录", exact=True)
        await switch_login.click(timeout=10000)

        username_input = page.get_by_role(
            "textbox",
            name="请输入账号名/手机号",
            exact=True,
        )
        password_input = page.get_by_role(
            "textbox",
            name="请输入密码",
            exact=True,
        )
        try:
            await username_input.fill(username, timeout=10000)
            await password_input.fill(password, timeout=10000)
        except Exception as error:
            raise RuntimeError(f"{platform_name} 登录帐密填写失败") from error

        login_button = page.get_by_role(
            "button",
            name="登录",
            exact=True,
        )
        await login_button.click(timeout=10000)
        logger.info(f"{platform_name} 已提交账号密码，等待登录结果。")
        await page.wait_for_timeout(3000)

        if success_url_marker not in page.url.lower():
            try:
                await page.wait_for_url(
                    lambda url: success_url_marker in str(url).lower(),
                    timeout=60000,
                )
            except PlaywrightTimeoutError:
                logger.error(
                    f"{platform_name} 主动登录等待超过 60 秒，"
                    f"请在保留页面中人工检查；当前 URL: {page.url}"
                )
                return False

        logger.info(f"✓ {platform_name} 主动登录成功，最终 URL: {page.url}")
        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 主动登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_reduyun(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """使用平台 auth_params 中的帐密主动登录热度云，并按需选择店铺。"""
    platform_name = platform["name"]
    home_url = platform["home_url"]
    success_url_marker = _business_url_marker(home_url)
    auth_params = platform.get("auth_params")
    if not isinstance(auth_params, dict):
        logger.error(f"{platform_name} 缺少有效的 auth_params 配置。")
        return False

    username = auth_params.get("username")
    password = auth_params.get("password")
    shop_name = auth_params.get("shop_name")
    if not isinstance(username, str) or not username.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 username。")
        return False
    if not isinstance(password, str) or not password:
        logger.error(f"{platform_name} auth_params 缺少有效的 password。")
        return False
    if not isinstance(shop_name, str) or not shop_name.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 shop_name。")
        return False

    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始主动登录 {platform_name}: {home_url}")
        try:
            await page.goto(
                home_url,
                wait_until="domcontentloaded",
                timeout=30000,
            )
        except PlaywrightTimeoutError:
            logger.warning(
                f"访问 {platform_name} 商家后台等待超时，将根据当前页面继续判断。"
            )
        await page.wait_for_timeout(3000)

        if success_url_marker in page.url.lower():
            logger.info(f"✓ {platform_name} 当前会话已经登录: {page.url}")
        else:
            password_login = page.get_by_role(
                "tab",
                name="密码登录",
                exact=True,
            )
            await password_login.click(timeout=10000)

            username_input = page.get_by_role(
                "textbox",
                name="请输入11位手机号",
                exact=True,
            )
            password_input = page.get_by_role(
                "textbox",
                name="请输入密码",
                exact=True,
            )
            try:
                await username_input.fill(username, timeout=10000)
                await password_input.fill(password, timeout=10000)
            except Exception as error:
                raise RuntimeError(f"{platform_name} 登录帐密填写失败") from error

            login_button = page.get_by_role(
                "button",
                name="登录",
                exact=True,
            )
            await login_button.click(timeout=10000)

            shop_dialog = page.get_by_role(
                "dialog",
                name="请选择要进入的团队",
                exact=True,
            )
            try:
                await shop_dialog.wait_for(
                    state="visible",
                    timeout=10000,
                )
            except PlaywrightTimeoutError:
                logger.info(
                    f"{platform_name} 未出现店铺选择面板，继续等待登录成功 URL。"
                )
            else:
                target_group = shop_dialog.locator("div.group-item").filter(
                    has_text=shop_name,
                )
                target_shop = target_group.get_by_text(
                    shop_name,
                    exact=False,
                )
                logger.info(f"正在选择热度云店铺: {shop_name}")
                await target_shop.click(timeout=30000)

                enter_team_button = target_group.get_by_role(
                    "button",
                    name="进入团队",
                    exact=True,
                )
                await enter_team_button.click(timeout=30000)

            await page.wait_for_url(
                lambda url: success_url_marker in str(url).lower(),
                timeout=30000,
            )
            logger.info(f"✓ {platform_name} 主动登录成功，最终 URL: {page.url}")

        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 主动登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


async def login_jingzuanke(
    runtime: LoginRuntime,
    platform: Dict[str, Any],
) -> bool:
    """通过业务页重新登录提示进入鲸钻客帐密登录流程。"""
    platform_name = platform["name"]
    home_url = platform["home_url"]
    success_url_marker = _business_url_marker(home_url)
    auth_params = platform.get("auth_params")
    if not isinstance(auth_params, dict):
        logger.error(f"{platform_name} 缺少有效的 auth_params 配置。")
        return False

    username = auth_params.get("username")
    password = auth_params.get("password")
    if not isinstance(username, str) or not username.strip():
        logger.error(f"{platform_name} auth_params 缺少有效的 username。")
        return False
    if not isinstance(password, str) or not password:
        logger.error(f"{platform_name} auth_params 缺少有效的 password。")
        return False

    page = await runtime.context.new_page()
    succeeded = False

    try:
        logger.info(f"开始主动登录 {platform_name}: {home_url}")
        try:
            await page.goto(
                home_url,
                wait_until="domcontentloaded",
                timeout=30000,
            )
        except PlaywrightTimeoutError:
            logger.warning(
                f"访问 {platform_name} 业务页等待超时，将根据当前页面继续判断。"
            )
        await page.wait_for_timeout(3000)

        if success_url_marker in page.url.lower():
            logger.info(f"✓ {platform_name} 当前会话已经登录: {page.url}")
            succeeded = True
            return True

        logger.info(f"{platform_name} 当前 URL 未匹配业务页，进入帐密登录流程。")
        relogin_button = page.get_by_role(
            "button",
            name="重新登录",
            exact=True,
        )

        if await relogin_button.count() > 0:
            await relogin_button.click(timeout=10000)

        account_login = page.get_by_role(
            "button",
            name="账号密码登录",
            exact=True,
        )
        await account_login.click(timeout=10000)

        username_input = page.get_by_role(
            "textbox",
            name="请输入手机号",
            exact=True,
        )
        password_input = page.get_by_role(
            "textbox",
            name="请输入密码",
            exact=True,
        )
        try:
            await username_input.fill(username, timeout=10000)
            await password_input.fill(password, timeout=10000)
        except Exception as error:
            raise RuntimeError(f"{platform_name} 登录帐密填写失败") from error

        login_button = page.get_by_role(
            "button",
            name="登录",
            exact=True,
        )
        await login_button.click(timeout=10000)
        await page.wait_for_url(
            lambda url: success_url_marker in str(url).lower(),
            timeout=30000,
        )

        logger.info(f"✓ {platform_name} 主动登录成功，最终 URL: {page.url}")
        succeeded = True
        return True
    except Exception as error:
        logger.error(f"{platform_name} 主动登录失败，保留当前页面供人工处理: {error}")
        return False
    finally:
        if succeeded and not page.is_closed():
            try:
                await page.close()
            except Exception as error:
                logger.warning(f"关闭 {platform_name} 成功预检页失败: {error}")


LOGIN_FLOW_REGISTRY: Dict[str, LoginFlow] = {
    "pkl_cookie": login_with_pkl_cookie,
    "1688_button_login": login_1688,
    "tmall_supermarket_active_login": login_tmall_supermarket,
    "qianniu_workbench_active_login": login_qianniu_workbench,
    "dou_shop_active_login": login_dou_shop,
    "kuaishou_xiaodian_active_login": login_kuaishou_xiaodian,
    "pdd_active_login": login_pdd,
    "reduyun_active_login": login_reduyun,
    "jingzuanke_active_login": login_jingzuanke,
}


def get_login_flow(auth_mode: str) -> Optional[LoginFlow]:
    """返回认证模式对应的具体流程。"""
    return LOGIN_FLOW_REGISTRY.get(auth_mode)
