# 插件 API（v1）

> 状态：已实现并通过端到端验证（`frontend/scripts/plugin-shots.py`）。
> 参考实现：`rust-backend/data/plugins/hello-dashboard/`（可直接复制改造）。

## 总览

插件 = 一个目录 + `plugin.toml` 清单 + `plugin.js` 入口 + 可选的 `ui/` 资源。

```text
plugins/
  my-plugin/
    plugin.toml      # 清单：身份、能力声明、Hook、UI 扩展
    plugin.js        # 入口：plugin.onHook / plugin.onRequest
    ui/              # 前端资源（iframe 渲染）
      index.html     # 自定义页面
      header.html    # 顶栏弹出面板
      widget.html    # 仪表盘卡片
      settings.html  # 设置区块
      skin.css       # 注入样式
      bridge.js      # 与宿主通信的垫片（参考实现，直接抄走用）
```

运行时是 QuickJS：一个插件一条 OS 线程、一个独立 realm、8MB 内存上限、
Hook 50ms / 自定义请求 5s 超时，超时即标记中毒（poisoned），后续调用直接跳过。

## `plugin.toml`

```toml
id = "my-plugin"                # 小写字母/数字/./-/_，字母开头
name = "我的插件"
version = "1.0.0"               # semver
api_version = "1"               # 当前只支持 1

permissions = ["ui:inject", "kv:store"]   # 能力白名单，未声明的一律拒绝
hooks = ["request.ingress"]               # 要挂载的 Hook
entrypoint = "plugin.js"

[[ui_extensions]]
kind = "sidebar_item"
group = "plugin"                # chat / general / personal / admin / plugin
title = "我的插件"
icon = "gauge"                  # lucide 图标名（kebab-case，白名单内）
path = "/p/my-plugin"
required_role = 1               # 0=所有人 1=用户 10=管理员 100=超管
order = 10
```

### 能力（permissions）

| 能力 | 解锁的 API | 危险 |
| --- | --- | --- |
| `net:http` | `host.http.request`（域名白名单） | |
| `kv:store` | `host.kv.get/set/del` | |
| `db:read` | `host.db.query`（仅 `plugin_` 前缀表） | |
| `db:write` | 写 `plugin_` 前缀表 | ★ |
| `secrets:read` | `host.config.get`（敏感键） | ★ |
| `ui:inject` | 任何 UI 扩展（清单或运行时） | |
| `log:write` | `host.log` | |
| `metrics:write` | 指标 | |
| `admin:api` | 管理面 API | ★ |
| `cron` | 定时任务 | |
| `worker` | 后台 worker | |

★ = 高危，安装时必须二次确认。

## JS 契约

```js
// 必须实现：请求切面。返回 null = 不干预。
plugin.onHook = function (hook, ctx) {
  // 'skip' | { action:'replace', payload } | { action:'reject', message, status }
  return null
}

// 可选：插件 UI 的服务端入口。iframe 里调 napi.request(method, payload) 到这里。
plugin.onRequest = function (method, ctx) {
  // ctx = { payload, user: { id, username, role } }
  return { ok: true }
}
```

### `host.*` API

```js
host.log(level, msg)
host.config.get(key)                       // 敏感键需 secrets:read
host.kv.get(key) / set(key, val) / del(key)   // 自动加 plugin_kv.<id>. 前缀
host.http.request({ method, url, headers, body, timeout_ms })
host.db.query(sql, params)                 // 表名必须含 plugin_
host.ui.register({ kind, ... })            // 运行时追加 UI 扩展
```

运行时 `host.ui.register` 只允许 `sidebar_item / page / slot / widget`；
`header_item / user_menu_item / settings_section / style` 必须写在清单里、
安装时由管理员过目。

## UI 扩展（8 种）

| kind | 位置 | 必填 | 效果 |
| --- | --- | --- | --- |
| `sidebar_item` | 侧边栏 | title, path | 加一个菜单项（按 `group` 分组，`plugin` 组固定在 admin 前） |
| `page` | 独立页 | path, entry | `/p/<path>` 整页 iframe |
| `slot` | 具名插槽 | slot, entry | `<PluginSlot name="..."/>` 处渲染 |
| `widget` | 仪表盘 | slot, entry | 卡片，默认 80px 高，支持 resize 上报 |
| `header_item` | 顶栏 | title + (path 或 entry) | 有 `entry` 弹面板，只有 `path` 直接跳转 |
| `user_menu_item` | 头像菜单 | title, path | 菜单追加一项 |
| `settings_section` | 系统设置页底部 | title, entry | 卡片区块（管理员页，需 `required_role=100` 才有体感） |
| `style` | 全局 | entry (.css) | 注入 `<style>`，卸载插件时随之移除 |

所有会渲染插件代码的 kind（含 `style`）都要求 `ui:inject`；未声明的插件，
其 UI 扩展不会下发到前端。

## iframe ↔ 宿主消息桥

裸协议（`bridge.js` 是它的 Promise 封装，建议直接抄走）：

| 方向 | 消息 | 说明 |
| --- | --- | --- |
| iframe → 宿主 | `plugin:ready` | 就绪信号，宿主随后回 init |
| 宿主 → iframe | `plugin:init` | `{plugin_id, user, locale, theme}` |
| iframe → 宿主 | `plugin:resize` | `{height}` 自适应高度（80–2000px） |
| iframe → 宿主 | `plugin:toast` | `{level: info/success/warning/error, message}` |
| iframe → 宿主 | `plugin:navigate` | `{path}` 宿主路由跳转 |
| iframe → 宿主 | `plugin:badge` | `{count}` 角标（广播为 `plugin:badge` 事件） |
| iframe → 宿主 | `plugin:rpc` | `{id, method, payload}` |
| 宿主 → iframe | `plugin:rpc:result` | `{id, ok, data, error}` |

**令牌不出宿主**：iframe 里拿不到 access token，所有需要鉴权的调用经
`napi.request()` 由宿主的 api 客户端代发到
`POST /api/plugin/<id>/rpc/<method>`（登录即可，需鉴权）。

## REST 端点

| 方法与路径 | 说明 |
| --- | --- |
| `GET /api/plugin/ui` | 登录可见的 UI 扩展清单（带 `required_role` 由前端过滤） |
| `GET /api/plugin` | 已加载插件摘要（管理页） |
| `POST /api/plugin/rescan` | 重扫插件目录（管理员） |
| `GET /api/plugin/{id}/assets/{*path}` | 静态资源（防目录穿越，no-cache） |
| `POST /api/plugin/{id}/rpc/{method}` | 调 `plugin.onRequest`（登录即可） |
| `GET /api/plugin/task` | `/task-plugins` 页清单（兼容原版形状） |
| `GET /api/plugin/task/{key}/versions` | 版本记录 |
| `POST /api/plugin/task/{key}/status` | 启用/停用（enabled=false 只摘出运行时，不动盘） |
| `POST /api/plugin/task/{key}/activate` | 激活版本（单版本插件恒成功） |
| `DELETE /api/plugin/task/{key}/versions/{version}` | 停用并移出运行时 |
| `GET/PUT /api/plugin/task/marketplace/sources` | 市场源（未接入，空） |
| `POST /api/plugin/task` / `.../{key}/dryrun` | 明确拒绝：本版本插件按目录安装、不支持 dry-run |

## 内置 Hook（27 个）

见 `crates/plugin/src/hooks.rs` 的 `Hook::ALL`。常用的：

- `request.ingress` / `request.model_map` / `request.before_upstream` / `request.after_upstream`
- `response.log_before` / `response.log_after`
- `system.startup`

## 验证

```bash
bash scripts/dev-backend.sh                 # 起后端（自动加载 plugins/）
cd frontend && pnpm dev                     # 起前端（3001，代理到 3000）
python3 frontend/scripts/plugin-shots.py    # 8 个扩展点逐项断言
python3 frontend/scripts/page-shots.py      # 28 页回归（0 崩溃 / 0 失败请求）
cargo test -p nac-plugin                    # 清单校验 / 环检测 / Hook 解析等 25 个测试
```


## 市场源与插件详情（补充）

- `GET /api/plugin/task/marketplace/sources`：内置官方源（newapi.ai 主站与 GitHub 镜像）+ 社区源 + 管理员自定义源（存 options 表 `plugin_marketplace_sources`），内置源不可删除。
- `PUT /api/plugin/task/marketplace/sources`：整体保存；与内置 URL 相同的行被过滤，只持久化自定义部分。
- `GET /api/plugin/task/{key}`：单插件详情（概览 / 源码文本 / 版本记录 / transform_hooks），详情抽屉的 Overview 标签依赖此端点。
- 「启用插件」全局开关已按需求移除（插件始终启用；单个插件仍可在插件卡片上单独启停）。
