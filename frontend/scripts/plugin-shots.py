"""插件扩展点的真实渲染验证。

逐项验证「插件能对界面做什么」，不靠目测：
1. `header_item` —— 顶栏出现按钮，点开是插件自己的面板；
2. `user_menu_item` —— 头像菜单里多一项；
3. `settings_section` —— 系统设置页底部出现插件区块；
4. `page` + `rpc` —— 插件页按钮能调通后端并弹 toast；
5. `style` —— 注入的 CSS 真的进了 `<style>`。

用法：python3 frontend/scripts/plugin-shots.py [base_url]
"""

import asyncio
import sys

from playwright.async_api import async_playwright

BASE = sys.argv[1] if len(sys.argv) > 1 else "http://localhost:3001"
USERNAME = "root"
PASSWORD = "w9behaJvJkP3bqqP"
OUT = "/tmp/plugin-ext"


async def login(page):
    await page.goto(f"{BASE}/sign-in", wait_until="networkidle")
    inputs = page.locator("input")
    await inputs.nth(0).fill(USERNAME)
    await inputs.nth(1).fill(PASSWORD)
    await page.get_by_role("button", name="Sign in").first.click()
    await page.wait_for_timeout(3500)


async def main():
    problems = []
    async with async_playwright() as p:
        browser = await p.chromium.launch()
        ctx = await browser.new_context(viewport={"width": 1440, "height": 900})
        page = await ctx.new_page()
        errors = []
        failed_urls = []
        page.on("pageerror", lambda e: errors.append(str(e)[:200]))
        page.on(
            "console",
            lambda m: errors.append(f"console.error: {m.text[:160]}")
            if m.type == "error"
            else None,
        )

        def on_resp(resp):
            if "/api/" in resp.url and resp.status >= 400:
                failed_urls.append(f"{resp.status} {resp.url.split(BASE)[-1]}")

        page.on("response", on_resp)

        await login(page)

        # ---- 1. 顶栏按钮 ----
        await page.goto(f"{BASE}/dashboard", wait_until="networkidle")
        await page.wait_for_timeout(1200)
        title_btn = page.locator('button[title="用量速览"]')
        header_ok = await title_btn.count()
        print(f"[header_item] 顶栏按钮数量: {header_ok}")
        if header_ok == 0:
            problems.append("顶栏没有渲染插件按钮")
        else:
            await title_btn.first.click()
            await page.wait_for_timeout(1500)
            frames = page.frames
            print(f"[header_item] 点击后 frame 数: {len(frames)}")
            await page.screenshot(path=f"{OUT}-header.png")
            await page.keyboard.press("Escape")

        # ---- 2. 头像菜单 ----
        # 右上角头像按钮是最后一个 icon button，用 role 太脆，直接找 aria
        avatar = page.locator("header button").last
        await avatar.click()
        await page.wait_for_timeout(600)
        menu_text = await page.inner_text("body")
        user_menu_ok = "我的用量速览" in menu_text
        print(f"[user_menu_item] 菜单里出现插件项: {user_menu_ok}")
        if not user_menu_ok:
            problems.append("头像菜单没有插件项")
        await page.screenshot(path=f"{OUT}-usermenu.png")
        await page.keyboard.press("Escape")

        # ---- 3. 设置区块 ----
        await page.goto(
            f"{BASE}/system-settings/site/system-info", wait_until="networkidle"
        )
        await page.wait_for_timeout(1500)
        await page.mouse.wheel(0, 20000)
        await page.wait_for_timeout(1200)
        body = await page.inner_text("body")
        settings_ok = "用量速览" in body
        print(f"[settings_section] 设置页出现插件区块: {settings_ok}")
        if not settings_ok:
            problems.append("设置页没有插件区块")
        await page.screenshot(path=f"{OUT}-settings.png")

        # ---- 4. 插件页 + rpc + toast ----
        await page.goto(f"{BASE}/p/hello-dashboard", wait_until="networkidle")
        await page.wait_for_timeout(2000)
        await page.screenshot(path=f"{OUT}-page.png")
        plugin_frame = None
        for f in page.frames:
            # 必须认准资源路径：主页面 URL（/p/hello-dashboard）也含插件名
            if "/api/plugin/" in (f.url or "") and "index.html" in (f.url or ""):
                plugin_frame = f
                break
        if plugin_frame is None:
            problems.append("插件页 iframe 没找到")
            print("[page] 没找到插件 iframe")
        else:
            btn = plugin_frame.locator("#btn-refresh")
            await btn.click()
            await page.wait_for_timeout(1200)
            hits = await plugin_frame.locator("#hits").inner_text()
            print(f"[page + rpc] 计数接口返回: {hits!r}")
            if hits.strip() in ("", "-", "读取失败"):
                problems.append(f"插件 rpc 调用失败: {hits!r}")

            toast_btn = plugin_frame.locator("#btn-toast")
            await toast_btn.click()
            await page.wait_for_timeout(600)
            toast_seen = await page.locator("[data-sonner-toast]").count()
            print(f"[toast] 宿主弹出 toast 数: {toast_seen}")
            if toast_seen == 0:
                problems.append("插件请求的 toast 没有出现")
            await page.screenshot(path=f"{OUT}-toast.png")

        # ---- 5. CSS 注入 ----
        styles = await page.evaluate(
            """() => Array.from(document.querySelectorAll('style[data-plugin-id]'))
                 .map(el => ({ id: el.dataset.pluginId, len: el.textContent.length }))"""
        )
        print(f"[style] 注入的插件样式: {styles}")
        if not styles:
            problems.append("插件 CSS 没有注入")

        if errors:
            print("!! 控制台错误:", errors[:5])
            problems.extend(errors[:3])
        if failed_urls:
            print("!! 失败请求:", sorted(set(failed_urls))[:8])

        await browser.close()

    print(f"\n问题数: {len(problems)}")
    for x in problems:
        print(" -", x)


if __name__ == "__main__":
    asyncio.run(main())
