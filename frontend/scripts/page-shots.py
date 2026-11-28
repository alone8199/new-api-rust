#!/usr/bin/env python3
"""逐页截图并报告错误。

用途：确认「界面与原版一致」不是只在首页成立。每页都记录
1) 是否落入错误边界，2) 是否有 pageerror，3) 是否有失败请求。
"""

import asyncio
import sys

from playwright.async_api import async_playwright

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:3002"
USERNAME = "root"
PASSWORD = "w9behaJvJkP3bqqP"
OUT = sys.argv[2] if len(sys.argv) > 2 else "/tmp/shots"

ROUTES = [
    "/dashboard/overview",
    "/keys",
    "/usage-logs",
    "/usage-logs/audit",
    "/profile",
    "/channels",
    "/users",
    "/models",
    "/pricing",
    "/wallet",
    "/redemption-codes",
    "/subscriptions",
    "/security",
    "/playground",
    "/task-plugins",
    "/request-processing",
    "/chat2link",
    "/rankings",
    "/system-info",
    "/system-settings",
    "/system-settings/site",
    "/system-settings/billing",
    "/system-settings/models",
    "/system-settings/security",
    "/system-settings/operations",
    "/system-settings/content",
    "/system-settings/auth",
    "/system-settings/request-policies",
]


def slug(route: str) -> str:
    return route.strip("/").replace("/", "-") or "index"


async def main() -> None:
    import os

    os.makedirs(OUT, exist_ok=True)
    problems: list[str] = []

    async with async_playwright() as p:
        browser = await p.chromium.launch()
        ctx = await browser.new_context(viewport={"width": 1440, "height": 900})
        page = await ctx.new_page()

        state = {"route": "", "errors": [], "failed": []}
        page.on("pageerror", lambda e: state["errors"].append(str(e)[:200]))

        def on_resp(resp):
            if "/api/" in resp.url and resp.status >= 400:
                state["failed"].append(f"{resp.status} {resp.url.split(BASE)[-1]}")

        page.on("response", on_resp)

        await page.goto(f"{BASE}/sign-in", wait_until="networkidle")
        inputs = page.locator("input")
        await inputs.nth(0).fill(USERNAME)
        await inputs.nth(1).fill(PASSWORD)
        await page.get_by_role("button", name="Sign in").first.click()
        await page.wait_for_timeout(3500)

        for route in ROUTES:
            state["route"] = route
            state["errors"].clear()
            state["failed"].clear()
            try:
                await page.goto(f"{BASE}{route}", wait_until="networkidle", timeout=20000)
            except Exception as exc:  # noqa: BLE001
                problems.append(f"{route}: 打开失败 {exc}")
                continue
            await page.wait_for_timeout(900)
            body = (await page.inner_text("body")).lower()
            crashed = "something went wrong" in body
            await page.screenshot(path=f"{OUT}/{slug(route)}.png")
            if crashed or state["errors"] or state["failed"]:
                line = f"{route}: crash={crashed} errors={state['errors'][:2]} failed={sorted(set(state['failed']))[:4]}"
                problems.append(line)
                print("!!", line)

        await browser.close()

    print(f"\n共 {len(ROUTES)} 个路由，{len(problems)} 个有问题")
    for p_ in problems:
        print(" -", p_)


if __name__ == "__main__":
    asyncio.run(main())
