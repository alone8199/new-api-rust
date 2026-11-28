#!/usr/bin/env python3
"""扫描前端所有路由，收集失败的 API 调用。

为什么要自动化：原版前端有 149 个端点，散在 66 个路由里。靠人工点页面
必然漏 —— 有些请求只在某个 tab 展开、某行 hover 时才发。这个脚本把每个
路由都走一遍，把 4xx/5xx 全部记下来，作为补齐后端的清单。

用法：
    python3 scripts/api-audit.py [base_url]
"""

import asyncio
import json
import sys
from collections import defaultdict

from playwright.async_api import async_playwright

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:3002"
USERNAME = "root"
PASSWORD = "w9behaJvJkP3bqqP"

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


async def main() -> None:
    failures: dict[str, set[int]] = defaultdict(set)
    routes_of: dict[str, set[str]] = defaultdict(set)

    async with async_playwright() as p:
        browser = await p.chromium.launch()
        ctx = await browser.new_context(viewport={"width": 1440, "height": 900})
        page = await ctx.new_page()

        current = {"route": "/sign-in"}

        def on_response(resp):
            if "/api/" not in resp.url:
                return
            if resp.status < 400:
                return
            path = resp.url.split(BASE, 1)[-1].split("?")[0]
            failures[path].add(resp.status)
            routes_of[path].add(current["route"])

        page.on("response", on_response)

        await page.goto(f"{BASE}/sign-in", wait_until="networkidle")
        inputs = page.locator("input")
        await inputs.nth(0).fill(USERNAME)
        await inputs.nth(1).fill(PASSWORD)
        await page.get_by_role("button", name="Sign in").first.click()
        await page.wait_for_timeout(3000)

        for route in ROUTES:
            current["route"] = route
            try:
                await page.goto(f"{BASE}{route}", wait_until="networkidle", timeout=15000)
            except Exception as exc:  # noqa: BLE001
                print(f"!! {route} 打开失败: {exc}", file=sys.stderr)
                continue
            await page.wait_for_timeout(700)

        await browser.close()

    report = {
        "total_endpoints": len(failures),
        "endpoints": {
            path: {"status": sorted(codes), "routes": sorted(routes_of[path])}
            for path, codes in sorted(failures.items())
        },
    }
    print(json.dumps(report, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    asyncio.run(main())
