"""ui-surgeon override 端到端视觉验证"""
import asyncio
import json
from playwright.async_api import async_playwright

BASE = "http://127.0.0.1:3205"
results = []


async def login(page, username, password):
    await page.goto(BASE + "/sign-in")
    await page.fill('input[name="username"], input#username, input[type="text"]', username)
    await page.fill('input[type="password"]', password)
    await page.keyboard.press("Enter")
    await page.wait_for_url("**/dashboard**", timeout=15000)


async def check(name, ok, detail=""):
    results.append((name, ok, detail))
    print(("PASS " if ok else "FAIL ") + name + (" | " + detail if detail else ""))


async def main():
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        ctx = await browser.new_context(viewport={"width": 1440, "height": 900})
        page = await ctx.new_page()
        errors = []
        page.on("console", lambda m: errors.append(m.text) if m.type == "error" else None)

        # ---------- 管理员 ----------
        await login(page, "root", "test123456")
        await page.wait_for_timeout(1500)

        body = await page.inner_text("body")
        await check("管理员登录", "仪表盘" in body or "Dashboard" in body or "概览" in body.lower())

        # 兑换码菜单应被隐藏
        redemption = await page.query_selector('a[href="/redemption-codes"]')
        hidden = False
        if redemption:
            hidden = await redemption.is_hidden()
        await check("原版「兑换码」菜单已被隐藏", redemption is None or hidden)

        # 顶栏魔改控制台（admin-only）：图标按钮，文字在 title 属性
        console_btn = await page.query_selector('header button[title="魔改控制台"]')
        await check("管理员可见「魔改控制台」顶栏项", console_btn is not None)
        if console_btn:
            await console_btn.click()
            await page.wait_for_timeout(1800)
            pop = ""
            for f in page.frames:
                if "ui-surgeon" in (f.url or "") and "console.html" in (f.url or ""):
                    try:
                        pop = await f.inner_text("body")
                    except Exception:
                        pass
            await check("魔改控制台弹窗显示角色说明", "普通用户看不见" in pop)
            await page.screenshot(path="/tmp/shot-console-popover.png")

        # /playground 整页替换（内容在 iframe 里）
        await page.goto(BASE + "/playground")
        await page.wait_for_timeout(2000)
        frames = page.frames
        pg_text = ""
        for f in frames:
            if "ui-surgeon" in (f.url or ""):
                try:
                    pg_text = await f.inner_text("body")
                except Exception:
                    pass
        await check("原版「操练场」已被插件页替换", "被插件替换" in pg_text)
        await page.screenshot(path="/tmp/shot-playground-magic.png", full_page=False)

        # host.api 按钮（iframe 内）
        clicked = False
        for f in page.frames:
            if "ui-surgeon" in (f.url or ""):
                try:
                    await f.click("#ping")
                    clicked = True
                    break
                except Exception:
                    pass
        if clicked:
            await page.wait_for_timeout(1200)
            out = ""
            for f in page.frames:
                if "ui-surgeon" in (f.url or ""):
                    try:
                        out = await f.inner_text("#out")
                    except Exception:
                        pass
            await check("host.api GET /api/status 通过插件返回 200", "200" in out, out[:80])
        else:
            await check("host.api GET /api/status 通过插件返回 200", False, "未找到插件 iframe")

        # ---------- 普通用户 ----------
        page2 = await ctx.new_page()
        await page2.goto(BASE + "/sign-in")
        await page2.fill('input[name="username"], input#username, input[type="text"]', "normaluser")
        await page2.fill('input[type="password"]', "Passw0rd123")
        await page2.keyboard.press("Enter")
        await page2.wait_for_timeout(4000)
        body2 = await page2.inner_text("body")
        await check("普通用户登录", "概览" in body2 or "Dashboard" in body2 or "仪表盘" in body2, body2[:60])

        header2 = await page2.inner_text("header") if await page2.query_selector("header") else ""
        console_btn2 = await page2.query_selector('header button[title="魔改控制台"]')
        await check("普通用户看不到「魔改控制台」", console_btn2 is None)

        # 普通用户操练场同样被替换（override 未限角色）
        await page2.goto(BASE + "/playground")
        await page2.wait_for_timeout(2000)
        pg2 = ""
        for f in page2.frames:
            if "ui-surgeon" in (f.url or ""):
                try:
                    pg2 = await f.inner_text("body")
                except Exception:
                    pass
        await check("普通用户访问 /playground 同样看到魔改页", "被插件替换" in pg2)
        await page2.screenshot(path="/tmp/shot-playground-user.png")

        react_errs = [e for e in errors if "Warning" not in e and "net::" not in e]
        await check("无 React 运行时错误", len(react_errs) == 0, "; ".join(react_errs[:2]))

        await browser.close()

    passed = sum(1 for _, ok, _ in results if ok)
    print(f"\n结果: {passed}/{len(results)} 通过")
    raise SystemExit(0 if passed == len(results) else 1)


asyncio.run(main())
