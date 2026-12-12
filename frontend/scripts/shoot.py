"""截图脚本：登录后逐页截取亮/暗两套主题。

用法：后端跑在 :3000，前端 `pnpm dev` 跑在 :5174，然后
    python3 scripts/shoot.py
产物落在 ../docs/screenshots/new-*.png
"""
import asyncio
from playwright.async_api import async_playwright

BASE = "http://localhost:5174"
USER = "root"
PWD = "aHQvTZRFGPKFeBzH"

PAGES = [
    ("dashboard", "/dashboard"),
    ("tokens", "/tokens"),
    ("channels", "/admin/channels"),
    ("users", "/admin/users"),
    ("logs", "/logs"),
    ("wallet", "/wallet"),
    ("profile", "/profile"),
    ("admin", "/admin"),
]

OUT = "docs/screenshots"


async def login(page):
    await page.goto(BASE + "/login", wait_until="networkidle")
    inputs = page.locator("input")
    await inputs.nth(0).fill(USER)
    await inputs.nth(1).fill(PWD)
    await page.get_by_role("button", name="登录").first.click()
    await page.wait_for_timeout(2200)


async def main():
    async with async_playwright() as p:
        browser = await p.chromium.launch()

        ctx = await browser.new_context(viewport={"width": 1440, "height": 900})
        page = await ctx.new_page()
        await login(page)

        for theme in ("light", "dark"):
            await page.evaluate(f"localStorage.setItem('nac.theme','{theme}')")
            await page.reload(wait_until="networkidle")
            await page.wait_for_timeout(700)
            await page.screenshot(path=f"{OUT}/new-login-{theme}.png") if False else None
            for name, path in PAGES:
                await page.goto(BASE + path, wait_until="networkidle")
                await page.wait_for_timeout(650)
                await page.screenshot(path=f"{OUT}/new-{name}-{theme}.png")

        # 登录页单独截（先登出再进）
        await page.evaluate("localStorage.setItem('nac.theme','light')")
        await ctx.clear_cookies()
        await page.goto(BASE + "/login", wait_until="networkidle")
        await page.wait_for_timeout(700)
        await page.screenshot(path=f"{OUT}/new-login-light.png")
        await ctx.close()

        ctx2 = await browser.new_context(viewport={"width": 390, "height": 844})
        page2 = await ctx2.new_page()
        await login(page2)
        await page2.goto(BASE + "/tokens", wait_until="networkidle")
        await page2.wait_for_timeout(650)
        await page2.screenshot(path=f"{OUT}/new-mobile-tokens.png")
        await ctx2.close()
        await browser.close()


asyncio.run(main())
