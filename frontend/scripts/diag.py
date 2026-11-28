#!/usr/bin/env python3
"""诊断单页崩溃原因：打印 console 错误与失败请求。

React 的 ErrorBoundary 会吞掉异常、只渲染兜底文案，`pageerror` 不会触发。
所以必须监听 `console.error` 才能拿到真实堆栈。
"""

import asyncio
import sys

from playwright.async_api import async_playwright

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:3002"
ROUTES = sys.argv[2:] or ["/usage-logs"]


async def main() -> None:
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        ctx = await browser.new_context(viewport={"width": 1440, "height": 900})
        page = await ctx.new_page()

        page.on("pageerror", lambda e: print("  PAGEERROR:", str(e)[:300]))

        def on_console(msg):
            if msg.type != "error":
                return
            text = msg.text
            if "Failed to load resource" in text:
                return
            print("  CONSOLE:", text[:600].replace("\n", " "))

        page.on("console", on_console)

        await page.goto(f"{BASE}/sign-in", wait_until="networkidle")
        inputs = page.locator("input")
        await inputs.nth(0).fill("root")
        await inputs.nth(1).fill("w9behaJvJkP3bqqP")
        await page.get_by_role("button", name="Sign in").first.click()
        await page.wait_for_timeout(3000)

        for route in ROUTES:
            print(f"\n=== {route}")
            await page.goto(f"{BASE}{route}", wait_until="networkidle")
            await page.wait_for_timeout(1500)
            body = await page.inner_text("body")
            if "something went wrong" in body.lower():
                print("  CRASHED")

        await browser.close()


if __name__ == "__main__":
    asyncio.run(main())
