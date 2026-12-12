import asyncio
from playwright.async_api import async_playwright

BASE = "http://localhost:3001"


async def main():
    async with async_playwright() as p:
        b = await p.chromium.launch()
        ctx = await b.new_context(viewport={"width": 1440, "height": 900})
        pg = await ctx.new_page()
        await pg.goto(BASE + "/sign-in", wait_until="networkidle")
        await pg.wait_for_timeout(1200)
        await pg.screenshot(path="docs/screenshots/orig-signin.png")

        inputs = pg.locator("input")
        print("inputs", await inputs.count())
        await inputs.nth(0).fill("root")
        await inputs.nth(1).fill("aHQvTZRFGPKFeBzH")
        await pg.screenshot(path="docs/screenshots/orig-signin-filled.png")
        btn = pg.get_by_role("button", name="Sign in").first
        await btn.click()
        await pg.wait_for_timeout(3000)
        print("url", pg.url)
        await pg.screenshot(path="docs/screenshots/orig-dashboard.png")
        for name, path in [("keys", "/keys"), ("channels", "/channels"), ("users", "/users")]:
            await pg.goto(BASE + path, wait_until="networkidle")
            await pg.wait_for_timeout(1200)
            await pg.screenshot(path=f"docs/screenshots/orig-{name}.png")
        await b.close()


asyncio.run(main())
