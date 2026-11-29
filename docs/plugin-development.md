# 插件开发指南

new-api-rust 内置基于 **QuickJS 沙箱** 的插件系统。插件可以为后台添加侧边栏菜单、整页应用、仪表盘卡片、顶栏按钮、头像菜单项、设置区块与全局样式，还可以在请求链路的 27 个扩展点上拦截 / 改写流量——全部在一个受限的 JavaScript 沙箱里完成，宿主进程不会因插件崩溃而受影响。

> 💡 参考实现：[`rust-backend/data/plugins/hello-dashboard/`](../rust-backend/data/plugins/hello-dashboard/) 是一个完整可运行的示例插件，直接复制它改造是最快的起步方式。

---

## 目录

- [快速开始](#快速开始)
- [插件结构](#插件结构)
- [`plugin.toml` 清单参考](#plugintoml-清单参考)
- [JS 入口契约](#js-入口契约)
- [Host API 参考](#host-api-参考)
- [UI 扩展点（8 种）](#ui-扩展点8-种)
- [iframe ↔ 宿主消息桥](#iframe--宿主消息桥)
- [Hook 全表（27 个）](#hook-全表27-个)
- [运行时限制](#运行时限制)
- [本地开发与调试](#本地开发与调试)
- [发布与市场源](#发布与市场源)
- [REST 端点参考](#rest-端点参考)
- [FAQ](#faq)

---

## 快速开始

1. 复制示例插件：

```bash
cp -r rust-backend/data/plugins/hello-dashboard rust-backend/data/plugins/my-plugin
```

2. 修改 `plugin.toml` 里的 `id`（必须唯一，小写字母/数字/`.`/`-`/`_`，字母开头）。

3. 重启服务，或以管理员身份调用重扫接口：

```bash
curl -X POST -H "Authorization: Bearer <管理令牌>" http://localhost:3000/api/plugin/rescan
```

4. 刷新后台页面——侧边栏会出现你的插件菜单项。

---

## 插件结构

一个插件 = 一个目录，宿主启动与重扫时自动发现：

```text
data/plugins/
  my-plugin/
    plugin.toml      # 必需：清单（身份、权限声明、Hook、UI 扩展）
    plugin.js        # 必需：JS 入口
    ui/              # 可选：前端资源（由 iframe 渲染）
      index.html     #   page        —— 整页应用
      header.html    #   header_item —— 顶栏弹出面板
      widget.html    #   widget      —— 仪表盘卡片
      settings.html  #   settings_section —— 设置区块
      skin.css       #   style       —— 注入样式
      bridge.js      #   与宿主通信的垫片（参考实现，建议直接抄走）
```

**最小可用插件**只需要 `plugin.toml` + `plugin.js` 两个文件。

---

## `plugin.toml` 清单参考

```toml
# ---------- 身份 ----------
id          = "my-plugin"    # 必填，全局唯一；^[a-z][a-z0-9._-]*$
name        = "我的插件"      # 显示名
version     = "1.0.0"        # semver
api_version = "1"            # 插件 API 版本，当前只支持 "1"
author      = "you@example.com"
description = "一句话说明这个插件做什么"
license     = "MIT"

# ---------- 能力 ----------
permissions = ["ui:inject", "kv:store", "log:write"]   # 白名单，未声明的一律拒绝

# ---------- Hook ----------
hooks = ["request.ingress", "request.model_map"]        # 要挂载的扩展点

# ---------- 入口 ----------
entrypoint = "plugin.js"                                 # 默认即 plugin.js

# ---------- UI 扩展（可写多个 [[ui_extensions]]） ----------
[[ui_extensions]]
kind = "sidebar_item"
group = "plugin"
title = "我的插件"
icon = "puzzle"
path = "/p/my-plugin"
required_role = 1
order = 10
```

### 能力（permissions）一览

| 能力 | 解锁的 API | 风险 |
| --- | --- | --- |
| `net:http` | `host.http.request`（受域名白名单约束） | 低 |
| `kv:store` | `host.kv.get / set / del` | 低 |
| `db:read` | `host.db.query`（仅限 `plugin_` 前缀表） | 低 |
| `db:write` | 写 `plugin_` 前缀表 | ★ 高危 |
| `secrets:read` | `host.config.get`（敏感键） | ★ 高危 |
| `ui:inject` | 任何 UI 扩展（清单声明或运行时注册） | 低 |
| `log:write` | `host.log` | 低 |
| `metrics:write` | 写指标 | 低 |
| `admin:api` | `host.api.request` **总开关**：以宿主 root 身份调用任意内部端点（含插件管理） | ★ 高危 |
| `api:auth` | `host.auth.*`：登录、注册、登出、刷新、自身资料 | ★ 高危 |
| `api:users` | `host.users.*`：用户管理、额度、封禁、会话 | ★ 高危 |
| `api:topup` | `host.topup.*`：充值订单、兑换码核销 | ★ 高危 |
| `api:channels` | `host.channels.*`：渠道增删改查、测试、健康度 | ★ 高危 |
| `api:tokens` | `host.tokens.*`：API 令牌增删改查 | ★ 高危 |
| `api:logs` | `host.logs.*`：日志查询与导出 | ★ 高危 |
| `api:redemption` | `host.redemption.*`：兑换码生成与作废 | ★ 高危 |
| `api:groups` | `host.groups.*`：分组读写 | ★ 高危 |
| `api:models` | `host.models.*`：模型元数据与定价 | ★ 高危 |
| `api:options` | `host.options.*`：系统设置读写 | ★ 高危 |
| `api:data` | `host.data.*`：用量与流量统计 | ★ 高危 |
| `api:system` | `host.system.*`：公开站点信息（状态、公告、定价、排行） | 低 |
| `cron` | 定时任务（`system.cron`） | 中 |
| `worker` | 后台 Worker（`system.worker`） | 中 |

★ 高危能力在管理员安装/启用插件时会要求二次确认。

**为什么要分细粒度**：`api:*` 系列都通过内部桥以 root 身份执行，能力等价于管理员。
过去只有一个 `admin:api` 总开关，装一个「日志分析」插件也得把整个管理面交出去。
现在管理员可以只批 `api:logs`，该插件就只能打 `/api/log*`，越权调用会被宿主在桥内直接拒绝：

```
缺少 api:users 权限（路径 /api/user）
```

申请了 `admin:api` 的插件不受路径限制（总开关语义）；只申请细粒度权限的插件
只能访问各自命名空间覆盖的端点，`host.api.request` 打表外路径同样会被拒。

---

## JS 入口契约

`plugin.js` 在一个独立的 QuickJS realm 中执行，一个插件一条 OS 线程。全局对象 `plugin` 与 `host` 由宿主注入。

### `plugin.onHook(hook, ctx)` —— 请求切面（必需）

同步执行。返回值语义：

| 返回值 | 效果 |
| --- | --- |
| `null` / 不返回 | 不干预，宿主按原样继续 |
| `{ action: 'skip' }` | 跳过（等效不干预，但记录一条统计） |
| `{ action: 'replace', payload: {...} }` | 用 `payload` 替换该阶段的上下文数据 |
| `{ action: 'reject', message: '...', status: 403 }` | 直接拒绝请求，不再转发上游 |

`ctx` 的形状因 Hook 而异（入站请求包含 `path` / `body` / `headers`，模型映射包含 `model`，等等），详见 [Hook 全表](#hook-全表27-个)。

```js
plugin.onHook = function (hook, ctx) {
  if (hook === 'request.model_map') {
    const alias = { fast: 'gpt-4o-mini', smart: 'gpt-4o' }
    if (alias[ctx.model]) {
      return { action: 'replace', payload: { model: alias[ctx.model] } }
    }
    return null
  }
  return null
}
```

### `plugin.onRequest(method, ctx)` —— 插件后端入口（可选）

插件 UI（iframe）通过 `napi.request(method, payload)` 调用到这里。宿主已完成鉴权并把当前用户注入 `ctx.user`，**插件令牌不出宿主**，插件拿不到任何访问凭证。

```js
plugin.onRequest = function (method, ctx) {
  const payload = (ctx && ctx.payload) || {}
  const user = (ctx && ctx.user) || {}   // { id, username, role }

  if (method === 'stats') {
    return { hits: host.kv.get('hits'), viewer: user.username }
  }
  if (method === 'save') {
    host.kv.set(payload.key, String(payload.value))
    return { ok: true }
  }
  throw new Error('未知方法: ' + method)   // 异常会作为错误回给 iframe
}
```

---

## Host API 参考

| 函数 | 说明 | 所需能力 |
| --- | --- | --- |
| `host.log(level, msg)` | 写宿主日志，`level` ∈ `debug / info / warn / error` | `log:write` |
| `host.config.get(key)` | 读配置项；敏感键需要额外授权 | `secrets:read`（敏感键） |
| `host.kv.get(key)` | 读插件私有 KV（宿主自动加 `plugin_kv.<插件id>.` 前缀，插件间互不可见） | `kv:store` |
| `host.kv.set(key, val)` | 写插件私有 KV | `kv:store` |
| `host.kv.del(key)` | 删除插件私有 KV | `kv:store` |
| `host.http.request({ method, url, headers, body, timeout_ms })` | 向外发 HTTP 请求（域名受白名单约束） | `net:http` |
| `host.db.query(sql, params)` | 参数化 SQL；表名必须含 `plugin_` 前缀 | `db:read` / `db:write` |
| `host.kv.list(prefix)` | 枚举私有空间里以 `prefix` 开头的键（返回值已剥掉命名空间） | `kv:store` |
| `host.api.request({ method, path, body })` | **内部 API 桥**：以宿主 root 身份调用任意本机端点，返回 `{status, ok, data, body}`。令牌由宿主每次现铸，插件拿不到凭证 | `admin:api` |
| `host.ui.register({ kind, ... })` | **运行时**动态追加 UI 扩展 | `ui:inject` |

> `host.ui.register` 运行时只允许 `sidebar_item / page / slot / widget` 四种。

### 领域命名空间（对齐原版 new-api 端点）

每个函数返回统一的 `{ status, ok, data, body }`：`status` 是 HTTP 状态码，
`ok` 是 `2xx` 判定，`data` 已 `JSON.parse`（宿主响应体），`body` 是响应原文。
**非 2xx 不抛异常**（业务失败由插件自行降级），**桥级错误（缺权限）抛异常**。

| 命名空间 | 函数 | 端点 | 能力 |
| --- | --- | --- | --- |
| `host.system` | `status()` `notice()` `about()` `setup()` | `GET /api/status` `/notice` `/about` `/setup` | `api:system` |
| | `uptime()` `pricing()` `rankings()` `errorCodes()` `oauthProviders()` | `GET /api/uptime/status` `/pricing` `/rankings` `/error_codes` `/oauth/providers` | `api:system` |
| | `sendVerification(email)` | `POST /api/verification` | `api:system` |
| `host.auth` | `login(user, pass[, code])` `register(payload)` | `POST /api/user/login` `/register` | `api:auth` |
| | `logout()` `refresh()` `self()` | `POST /api/user/logout` `/auth/refresh`，`GET /api/user/self` | `api:auth` |
| | `updateSelf(patch)` `changePassword(payload)` `issueAccessToken(payload)` | `PUT /api/user/self` `/password`，`POST /api/user/token` | `api:auth` |
| `host.users` | `list(params)` `update(data)` `remove(id)` | `GET/PUT /api/user`，`DELETE /api/user/{id}` | `api:users` |
| | `setStatus(id, status)` `adjustQuota(id, delta)` | `POST /api/user/status` `/quota` | `api:users` |
| | `sessions()` `revokeSession(sid)` `revokeOtherSessions()` `accessTokens()` | `/api/user/sessions*` `/api/user/access_tokens` | `api:users` |
| `host.topup` | `list(params)` `complete(data)` | `GET /api/topup`，`POST /api/topup/complete` | `api:topup` |
| | `records(params)` `info()` `redeem(code)` | `/api/user/topup*` | `api:topup` |
| `host.channels` | `list(params)` `create(data)` `update(data)` `remove(id)` | `GET/POST/PUT /api/channel`，`DELETE /api/channel/{id}` | `api:channels` |
| | `setStatus(id, status)` `test(id[, model])` `health()` | `POST /api/channel/{id}/status` `/test`，`GET /api/channel/health` | `api:channels` |
| | `ops()` `modelsEnabled()` `defaultBaseUrls()` | `GET /api/channel/ops` `/models_enabled` `/default_base_urls` | `api:channels` |
| `host.tokens` | `list(params)` `create(data)` `update(data)` `remove(id)` `batchRemove(ids)` | `/api/token*` | `api:tokens` |
| `host.logs` | `list(params)` `stat(params)` `detail(id)` `export(params)` | `/api/log*` | `api:logs` |
| | `self(params)` `selfStat(params)` | `GET /api/log/self` `/self/stat` | `api:logs` |
| `host.redemption` | `list(params)` `create(data)` `void(ids)` | `GET/POST /api/redemption`，`POST /api/redemption/void` | `api:redemption` |
| `host.groups` | `all()` `available()` `upsert(data)` `remove(name)` | `/api/group*` | `api:groups` |
| `host.models` | `list()` `upsert(data)` `remove(name)` `pricing()` | `GET /api/models`，`PUT /api/model`，`GET /api/pricing` | `api:models` |
| `host.options` | `list(params)` `update(data)` | `GET/PUT /api/option` | `api:options` |
| `host.data` | `all(params)` `self(params)` | `GET /api/data` `/api/data/self` | `api:data` |
| `host.plugin` | `list()` `rescan()` | `GET /api/plugin`，`POST /api/plugin/rescan` | `admin:api` |

### 用插件造一个「子 new-api」

领域命名空间足够覆盖一个独立站点的全部业务，插件只需要自己的前端页面：

```js
plugin.onRequest = function (method, ctx) {
  const p = (ctx && ctx.payload) || {}

  if (method === 'signup') {
    // 1) 建账号：直接落宿主的用户体系（额度、分组、邀请码全都生效）
    const reg = host.auth.register({ username: p.username, password: p.password })
    if (!reg.ok) throw new Error(reg.data && reg.data.message)

    // 2) 签发一个长期 API 令牌并返回给调用方
    const tok = host.tokens.create({ name: p.username, unlimited_quota: true })
    return { key: tok.data.data.key }
  }

  if (method === 'usage') {
    // 3) 自己的用量看板：读日志 + 统计
    const stat = host.logs.selfStat({ start_timestamp: 0 })
    return stat.data.data
  }

  if (method === 'grant') {
    // 4) 管理员给用户充值：正数加、负数扣
    host.users.adjustQuota(p.user_id, p.delta)
    return { ok: true }
  }
}
```

同一个插件还能顺手把界面变成自己的站点：用 `override` 隐藏原版入口、
用 `style` 换肤、用 `page` 挂自己的首页——见下节。
> `header_item / user_menu_item / settings_section / style` 属于"全局观感"类扩展，
> 必须写在 `plugin.toml` 清单里，由管理员在安装时过目确认。

---

## 安装 / 停用 / 删除

三件事的边界很清楚，插件作者需要知道自己的代码在什么时候还在跑：

| 操作 | Hook | UI 扩展 | RPC | 磁盘 | 管理页列表 |
| --- | --- | --- | --- | --- | --- |
| 启用 | ✅ | ✅ | ✅ | 保留 | 显示（开） |
| 停用 | ❌ | ❌ | ❌（明确报「插件已停用」） | 保留 | **仍显示**（关闭态） |
| 删除 | ❌ | ❌ | ❌ | **删除目录 + 私有 KV** | 消失 |

- **停用是可逆的**：状态持久化在 `options.plugin_disabled`（JSON 数组），
  重启后不会自动恢复启用；管理页开关随时可以再打开。
- 停用的插件**不占用 QuickJS 线程**：只保留清单，用来渲染列表与详情。
- **删除是不可逆的**：插件目录、`plugin_kv.<id>.*` 全部清掉，等同于从未安装。

---

## UI 扩展点（8 种）

在 `plugin.toml` 里写一个或多个 `[[ui_extensions]]` 块：

| kind | 出现位置 | 必填字段 | 效果 |
| --- | --- | --- | --- |
| `sidebar_item` | 侧边栏 | `title`, `path` | 按菜单项；`group` 决定所在分组，`plugin` 组固定排在管理区之前 |
| `page` | 独立页面 | `path`, `entry` | 访问 `/p/<path>` 时整页 iframe 渲染 |
| `slot` | 具名插槽 | `slot`, `entry` | 在宿主预留的 `<PluginSlot name="..."/>` 位置渲染 |
| `widget` | 仪表盘 | `slot`, `entry` | 概览页卡片；默认 80px 高，内容变化时经消息桥上报自适应 |
| `header_item` | 顶栏 | `title` + (`path` 或 `entry`) | 有 `entry` 则点击弹出面板（不打断当前页），只有 `path` 则直接跳转 |
| `user_menu_item` | 头像菜单 | `title`, `path` | 头像下拉菜单追加一项 |
| `settings_section` | **系统设置 → 插件** | `title`, `entry` | 在系统设置的「插件」分组里独占一页；一个插件可声明多个，页内按 `title` 分段 |
| `style` | 全局样式 | `entry`（.css） | 注入 `<style>` 标签，插件停用时自动移除 |
| `override` | **魔改原版界面** | `target`, `action`（+ `entry`） | 删除/替换/嵌入原版 UI 的任意部分，见下节 |

所有会渲染插件代码的 kind（含 `style`）都要求 `ui:inject` 能力；未声明该能力的插件，其 UI 扩展不会下发到前端。

**`settings_section` 是可选的，默认不该声明。** 插件能靠内置默认值正常工作时（绝大多数情况），把开关放进它自己的页面就够了：没有插件声明设置分节时，系统设置的侧边栏里不会出现「插件」分组，管理员看到的仍是出厂状态。只有真的需要在系统设置里改的全局参数（例如影响整站的行为开关）才值得单独占一页。

通用可选字段：

```toml
required_role = 1   # 可见性：0=所有人 1=普通用户 10=管理员 100=超级管理员
order = 10          # 同一位置内的排序权重，越小越靠前
icon = "gauge"      # lucide 图标名（kebab-case，见 icon.ts 白名单）
```

> 🔐 **角色差异化是服务端强制的**：`GET /api/plugin/ui` 按当前用户角色过滤后才下发，`required_role = 10` 的项普通用户的清单里根本不存在——不只是「看不见」。给不同角色声明不同扩展，就能实现「同一个位置，管理员和用户看到不同内容」。

### `override` —— 魔改原版界面

`override` 是第 9 种扩展点，专门用来**修改/删除/替换内核自带的界面**，组合起来几乎可以完全魔改整个 new-api：

| target | action | 效果 |
| --- | --- | --- |
| `menu:<路径>` | `hide` | 隐藏侧边栏/菜单里指向该路径的项（如 `menu:/redemption-codes` 藏掉「兑换码」） |
| `dom:<css 选择器>` | `hide` | 隐藏任意命中的 DOM 元素（SPA 重渲染后自动重新应用） |
| `dom:<css 选择器>` | `embed` | 在元素内部嵌入插件 iframe |
| `route:<路径>` | `replace` | 整页替换原版路由页（`replace` 需要 `entry` 指向插件页面） |

```toml
[[ui_extensions]]
kind = "override"
target = "menu:/redemption-codes"   # 删除原版「兑换码」菜单
action = "hide"

[[ui_extensions]]
kind = "override"
target = "route:/playground"        # 操练场整页换成插件自己的页面
action = "replace"
entry = "playground.html"
title = "操练场（魔改版）"
```

插件停用/删除后所有 override 立即自动恢复原样。完整演示见 [`ui-surgeon`](../rust-backend/data/plugins/ui-surgeon/plugin.toml) 插件。

每种 kind 的完整示例见 [`hello-dashboard/plugin.toml`](../rust-backend/data/plugins/hello-dashboard/plugin.toml)——它把 8 种扩展点全部演示了一遍。

---

## iframe ↔ 宿主消息桥

插件前端跑在沙箱 iframe 里，与宿主的通信走 `postMessage` 裸协议：

| 方向 | 消息类型 | 载荷 | 说明 |
| --- | --- | --- | --- |
| iframe → 宿主 | `plugin:ready` | `{}` | 就绪信号（**必须最后发**），宿主收到后才推送 init |
| 宿主 → iframe | `plugin:init` | `{plugin_id, user, locale, theme}` | 初始化信息 |
| iframe → 宿主 | `plugin:resize` | `{height}` | 自适应高度（80–2000px，宿主据此调整 iframe） |
| iframe → 宿主 | `plugin:toast` | `{level, message}` | 弹宿主 toast，`level` ∈ `info/success/warning/error` |
| iframe → 宿主 | `plugin:navigate` | `{path}` | 让宿主路由跳转 |
| iframe → 宿主 | `plugin:badge` | `{count}` | 更新菜单角标 |
| iframe → 宿主 | `plugin:rpc` | `{id, method, payload}` | 调用插件的 `plugin.onRequest` |
| 宿主 → iframe | `plugin:init` | `{plugin_id, user, locale, theme, theme_vars}` | 初始化信息（`theme_vars` 是当前生效的设计令牌） |
| 宿主 → iframe | `plugin:theme` | `{theme, theme_vars}` | 用户切明暗 / 换主题色时推送 |
| 宿主 → iframe | `plugin:rpc:result` | `{id, ok, data, error}` | RPC 结果 |

不必手写这套协议——引一行宿主托管的运行时即可：

```html
<script src="/api/plugin/runtime.js"></script>
```

它提供 Promise API，并顺带处理样式注入、主题同步与高度自适应：

```js
await napi.request('stats')            // → plugin.onRequest('stats', {payload})
napi.toast('保存成功', 'success')       // 宿主 toast
napi.navigate('/usage-logs')           // 宿主路由跳转
napi.setBadge(12)                      // 菜单角标
napi.onInit(({ user, locale, theme }) => { /* 初始化 */ })
napi.fit()                             // 手动上报高度（自动自适应已开启，通常不需要）
```

> 🔒 **安全模型**：iframe 里拿不到宿主的访问令牌。所有需要鉴权的请求经 `napi.request()` 转发给宿主，由宿主携带当前用户凭证打到 `POST /api/plugin/<id>/rpc/<method>`，令牌永远不出宿主进程。

---

## 插件 UI：直接引用原版设计系统

插件页面是 iframe，宿主主文档的 CSS 变量进不来——这就是「插件一眼看去像贴上去的外挂」的根因。
宿主为此提供两个公共资产，插件引一行即可与后台同款：

```html
<link rel="stylesheet" href="/api/plugin/ui-kit.css" />
<script src="/api/plugin/runtime.js"></script>
```

`runtime.js` 若发现页面没有引 `ui-kit.css` 会自动补一个，所以实际只要引脚本也能看。

### 设计令牌

全部以 `--nac-*` 前缀暴露，值与宿主 `styles/theme.css` 一一对应：

| 变量 | 用途 |
| --- | --- |
| `--nac-background` / `--nac-foreground` | 页面底色与正文色 |
| `--nac-card` / `--nac-card-foreground` | 卡片 |
| `--nac-primary` / `--nac-primary-foreground` | 主色（管理员可换，跟随主题预设） |
| `--nac-muted` / `--nac-muted-foreground` | 次级底色与弱化文字 |
| `--nac-border` / `--nac-input` / `--nac-ring` | 描边、输入框、焦点环 |
| `--nac-destructive` | 危险操作 |
| `--nac-radius` | 圆角基准（宿主为 `1rem`，派生值自行 `calc`） |
| `--nac-font-sans` / `--nac-font-mono` | 字体栈（与宿主一致） |

**暗色与主题色不需要自己判断**：宿主在 iframe 就绪后下发当前令牌值，之后用户切明暗、
换配色都会再推一次 `plugin:theme`，`runtime.js` 直接写到根节点覆盖默认值。

### 组件类

| 类名 | 说明 |
| --- | --- |
| `nac-card` `nac-card-header` `nac-card-title` `nac-card-desc` | 卡片 |
| `nac-btn` + `nac-btn-primary` / `-outline` / `-ghost` / `-danger` / `-sm` | 按钮 |
| `nac-field` `nac-label` `nac-input` `nac-select` `nac-textarea` `nac-check` | 表单 |
| `nac-badge` + `nac-badge-primary` / `-danger` | 徽标 |
| `nac-table` | 表格（含表头与分隔线） |
| `nac-alert` + `nac-alert-danger` / `-success` | 提示条 |
| `nac-stack` `nac-row` `nac-row-between` `nac-grid` | 布局 |
| `nac-hint` `nac-muted` `nac-mono` `nac-empty` | 文本与空态 |

`body` 加 `class="nac"` 才会应用基础排版（字号 14、行高 1.6、字体栈）。嵌在宿主卡片里的
区块式扩展（`settings_section` / `slot`）不要自己画卡片和标题——宿主已经给了，再画一遍就是
「卡片套卡片、标题重复两遍」。

### 一个最小可用页面

```html
<!doctype html>
<html lang="zh-CN">
  <head>
    <meta charset="utf-8" />
    <link rel="stylesheet" href="/api/plugin/ui-kit.css" />
  </head>
  <body class="nac">
    <div class="nac-row-between">
      <h2 class="nac-card-title">我的面板</h2>
      <span class="nac-badge nac-badge-primary" id="state">加载中</span>
    </div>
    <table class="nac-table">
      <thead><tr><th>模型</th><th>次数</th></tr></thead>
      <tbody id="rows"></tbody>
    </table>
    <script src="/api/plugin/runtime.js"></script>
    <script>
      napi.onInit(function () {
        napi.request('stats').then(function (s) {
          document.getElementById('state').textContent = '已就绪'
          document.getElementById('rows').innerHTML = s.rows
            .map(function (r) { return '<tr><td>' + r.model + '</td><td>' + r.count + '</td></tr>' })
            .join('')
        })
      })
    </script>
  </body>
</html>
```

参考实现：`rust-backend/data/plugins/content-guard/ui/`（整页、顶栏区块、设置区块、仪表盘卡片四种形态）。

---

## Hook 全表（27 个）

命名规则 `{阶段}.{时机}`。清单里 `hooks = [...]` 声明了哪些 Hook，宿主才会调用。

### 请求阶段（12 个）

| Hook | 时机 | 可改写内容 |
| --- | --- | --- |
| `request.ingress` | 入站请求已解析、尚未鉴权 | 可查看原始 path / body / headers |
| `request.auth_before` | 鉴权前 | 可实现自定义鉴权方式 |
| `request.auth_after` | 鉴权后 | 用户身份已确定 |
| `request.token_validated` | 令牌校验通过后 | 分组 / 模型白名单已确认 |
| `request.quota_check_before` | 配额检查前 | 可改写预计消耗 |
| `request.body_rewrite` | 请求体改写 | 可修改 messages / 参数 |
| `request.model_map` | 模型名映射 | 可把 `gpt-4` 映射成渠道专属名 |
| `request.channel_select_before` | 渠道选择前 | 可替换整个路由算法 |
| `request.channel_select_after` | 渠道选择后 | 可调整候选渠道顺序 |
| `request.forward_before` | 转发前 | 最后一次改写 URL / Header / Body |
| `request.retry_decision` | 重试决策 | 可决定是否换渠道、是否放弃 |
| `request.rate_limit_decision` | 限流 / 熔断 / 风控决策 | 可放行、限流或拒绝 |

### 响应阶段（7 个）

| Hook | 时机 | 可改写内容 |
| --- | --- | --- |
| `response.header_rewrite` | 响应头 | 改写响应头 |
| `response.body_rewrite` | 非流式响应体 | 改写响应体 |
| `response.sse_chunk` | SSE 每帧 | 逐帧处理（**必须极快**，阻塞会拖慢流式输出） |
| `response.billing_before` | 计费计算前 | 可改 token 数 |
| `response.billing_after` | 计费计算后 | 可改最终额度 |
| `response.log_before` | 日志落库前 | 可注入自定义字段 |
| `response.outbound` | 响应出站前 | 最终改写机会 |

### 系统阶段（8 个）

| Hook | 时机 | 说明 |
| --- | --- | --- |
| `system.channel_health` | 渠道健康检查（定时） | 参与渠道健康判定 |
| `system.cron` | 定时任务 | 需 `cron` 能力 |
| `system.worker` | 后台 Worker | 需 `worker` 能力 |
| `system.audit` | 审计事件 | 订阅审计流 |
| `system.admin_route` | 注册自定义管理 API | 需 `admin:api` 能力 |
| `system.migration` | 插件数据表迁移 | 建插件自有表 |
| `system.startup` | 服务启动 | 一次性初始化 |
| `system.shutdown` | 服务停止 | 清理资源 |

---

## 运行时限制

| 限制项 | 值 | 超限后果 |
| --- | --- | --- |
| 内存上限 | 8 MB / 插件 | 分配失败即报错 |
| Hook 执行超时 | 50 ms | 标记中毒（poisoned），后续调用直接跳过 |
| `onRequest` 超时 | 5 s | RPC 返回错误 |
| 执行模型 | 单线程同步 | 不要在 `response.sse_chunk` 里做重活 |
| 隔离 | 独立 QuickJS realm + OS 线程 | 插件崩溃不影响宿主进程 |

中毒（poisoned）机制：连续超时或抛错的插件会被宿主熔断，停止调度直到重扫或重启——避免一个坏插件拖垮整条请求链路。

---

## 本地开发与调试

```bash
# 1. 把插件放进插件目录（路径可用配置项调整，默认相对工作目录 data/plugins/）
vim data/plugins/my-plugin/plugin.toml

# 2. 启动服务（自动加载插件），或热重扫
curl -X POST -H "Authorization: Bearer <管理令牌>" http://localhost:3000/api/plugin/rescan

# 3. 在后台「插件」页查看：清单校验、运行状态、启用/停用、详情（含源码）
```

调试技巧：

- `host.log('debug', ...)` 的输出会进入宿主日志（`RUST_LOG=debug` 时可见）；
- 清单校验失败（id 非法 / kind 不认识 / 权限拼错）会直接在插件列表页标红并给出原因；
- iframe 里按 F12 可看插件页自己的 console（iframe 沙箱内日志不进宿主）。

自动化验收脚本（仓库自带，可选）：

```bash
python3 frontend/scripts/plugin-shots.py   # 8 个扩展点端到端断言
python3 frontend/scripts/page-shots.py     # 28 页回归
cargo test -p nac-plugin                   # 清单校验 / 环检测 / Hook 解析
```

---

## 发布与市场源

后台「插件市场」页内置两个索引源（主源走 **jsDelivr CDN**，国内直连可达；备用为 GitHub 原始地址），管理员可以添加自己的源（存 options 表，内置源不可删除）：

- `https://cdn.jsdelivr.net/gh/alone8199/new-api-plugins-market@main/index.json`（主源，jsDelivr 分发）
- `https://raw.githubusercontent.com/alone8199/new-api-plugins-market/main/index.json`（备用，GitHub 原始地址）

市场仓库地址：https://github.com/alone8199/new-api-plugins-market ，收录规范见其 README。

管理接口：

```bash
# 查看市场源（内置 + 自定义）
GET /api/plugin/task/marketplace/sources

# 整体保存自定义源（每项为 {name, index_url}；与内置 URL 相同的行会被过滤，只持久化自定义部分）
PUT /api/plugin/task/marketplace/sources
Content-Type: application/json
[{"name": "我的源", "index_url": "https://my-team.example.com/plugins/index.json"}]
```

> 当前版本插件的安装方式是**目录安装**：把插件目录放进 `data/plugins/` 后重扫即可。市场源用于浏览与源管理；`POST /api/plugin/task`（从市场安装）与 dry-run 明确返回"不支持"。

---

## REST 端点参考

| 方法与路径 | 鉴权 | 说明 |
| --- | --- | --- |
| `GET /api/plugin/ui` | 登录 | 当前用户可见的 UI 扩展清单（**服务端按 `required_role` 过滤**，前端二次校验） |
| `GET /api/plugin/ui-kit.css` | 公开 | 插件设计系统：令牌 + `.nac-*` 组件类 |
| `GET /api/plugin/runtime.js` | 公开 | 插件运行时：消息桥 + 主题同步 + 高度自适应 |
| `GET /api/plugin` | 管理员 | 已加载插件摘要 |
| `POST /api/plugin/rescan` | 管理员 | 重扫插件目录 |
| `GET /api/plugin/{id}/assets/{*path}` | 登录 | 插件静态资源（防目录穿越，no-cache） |
| `POST /api/plugin/{id}/rpc/{method}` | 登录 | 调 `plugin.onRequest`（宿主代发鉴权） |
| `GET /api/plugin/{id}/rpc/{method}` | 登录 | RPC 的 GET 形态（查询参数整体作为 payload） |
| `GET /api/plugin/task` | 管理员 | 插件任务页清单 |
| `GET /api/plugin/task/{key}` | 管理员 | 单插件详情（概览 / 源码 / 版本记录） |
| `GET /api/plugin/task/{key}/versions` | 管理员 | 版本记录 |
| `POST /api/plugin/task/{key}/status` | 管理员 | 启用 / 停用：停用只摘出运行时（Hook、UI、RPC 全部下线），目录保留、列表仍在，状态写入 `options.plugin_disabled`，重启后保持 |
| `POST /api/plugin/task/{key}/activate` | 管理员 | 激活指定版本 |
| `DELETE /api/plugin/task/{key}` | 管理员 | **全量删除**：摘除运行时 + 清私有 KV + 删插件目录（含全部版本存档），不可逆 |
| `DELETE /api/plugin/task/{key}/versions/{version}` | 管理员 | 停用并移出运行时（兼容旧前端的温和形态） |
| `GET / PUT /api/plugin/task/marketplace/sources` | 管理员 | 市场源列表 / 保存 |

---

## FAQ

**Q：插件能让后台界面变样吗？**
可以，而且有两档力度：轻量用 `style` 扩展注入 CSS 换皮；想**删除、替换、嵌入原版界面**的任意部分（菜单、页面、DOM 元素），用 `override` 扩展——它可以完全魔改整个 new-api，插件停用后一切自动还原。

**Q：`onHook` 里能发网络请求吗？**
能，前提是声明 `net:http` 能力且目标域名在白名单内。但 Hook 上限 50ms，重的活请放到 `system.worker` 里。

**Q：怎么存数据？**
轻量数据用 `host.kv`（自动隔离前缀）；结构化数据在 `system.migration` 里建 `plugin_` 前缀的自有表，再经 `host.db.query` 读写。

**Q：插件坏了会拖垮服务吗？**
不会。插件跑在独立 QuickJS realm + OS 线程里，超时/崩溃会被标记中毒并熔断，宿主进程不受影响；宿主重启或重扫后恢复。

**Q：为什么我的 `header_item` 用 `host.ui.register` 注册不生效？**
全局观感类扩展（`header_item / user_menu_item / settings_section / style`）只允许写在清单里，由管理员安装时过目；运行时只能注册 `sidebar_item / page / slot / widget`。
