# 基线 06 · 旧扩展点 → 新插件 Hook 映射表（初稿）

> 本表是阶段 7 的输入。原则：**先盘清现状，再判断"替换/增强/新建"**，避免把已存在的成熟能力当作空白重造。
> 结论先行：当前仓库已有一套**可用的插件体系**（JS + goja 类运行时，协议 v1），但它是**驱动/请求处理**导向的，缺少 WASM 隔离、缺少前端 UI 注入、缺少统一权限模型。

## 一、现有扩展机制全景

| # | 机制 | 实现位置 | 运行时形态 | 能力边界 |
|---|---|---|---|---|
| E1 | 内置渠道适配器 | `relay/channel/*`（41 个目录） | Go 编译期，`switch channel.Type` 分发 | 新增厂商必须改主仓代码 |
| E2 | Provider 插件（任务/驱动） | `plugins/tasks/*`（内置 12 个）+ 上传 | JS（`pkg/jsplugin` + `pluginkit`），`//go:embed` 内置 | 自定义厂商任务流、原生路由、协议声明 |
| E3 | 请求处理插件 | `relay/requestplugin` + `pluginkit` 请求处理部分 | JS | 4 个 stage + reply + report |
| E4 | 中间件链 | `middleware/*`（43 文件） | Go，Gin 洋葱 | 鉴权/限流/CORS/压缩/审计，顺序固定 |
| E5 | 计费表达式 | `pkg/billingexpr` + `setting/billing_setting` | 表达式语言（Go 求值） | 按模型/分组/时段自定义计费 |
| E6 | 参数与 Header 覆盖 | 渠道 `param_override` / `header_override` | JSON + 表达式（`pkg/requestpatch`） | 单渠道级改写，无跨渠道逻辑 |
| E7 | 模型映射/重定向 | 渠道 `model_mapping`、`setting/ratio_setting` | Go，转发前替换 | 名称替换，无动态决策 |
| E8 | 任务轮询 | `service/task_polling.go` | Go 定时器 | 固定间隔，插件通过 `buildQueryRequest` 参与 |
| E9 | 自定义 OAuth | `custom_oauth_providers` 表 + `oauth/` 包 | Go + 表配置 | 新增 IdP 免改码，但仅限 OAuth2 标准流 |
| E10 | 内容审核 | `plugins/content-moderation`（内置插件） | JS | 请求/响应关键词拦截 |
| E11 | 设置项 | `options` 表 + `setting/*` | Go，热更新 | 全局配置，无插件级命名空间 |
| E12 | 前端嵌入 | 首页/关于页 `iframe` + HTML/Markdown | 纯前端 | 仅内容级嵌入，**无组件级注入** |

## 二、E2/E3 现有 Hook 清单（协议 v1）

### 2.1 Provider/驱动部分（任务插件）

| Hook | 触发时机 | 入参 | 出参 | 现有调用点 |
|---|---|---|---|---|
| `resolveRequest` | 请求进入插件路由后，判定归属 | `NativeDecodeContext` | `TaskIntent`（submit/query） | `jsplugin.Routing` |
| `buildSubmitRequest` | 提交上游前构造请求 | `DriverContext` | `RequestDescriptor` | `relay/plugin_protocol.go` |
| `parseSubmitResponse` | 解析提交响应 | `DriverContext, UpstreamResponse` | `{taskId, taskData, immediate?, state?}` | 同上 |
| `parseSubmitEvent` / `parseSubmitEventDelta` | 提交返回 SSE 时逐帧解析 | `DriverContext, SubmitEvent, state` | `{state, done}` / JSON Patch | `pluginkit/engine.go` |
| `buildQueryRequest` | 轮询/查询构造请求 | `TaskQueryContext` | `RequestDescriptor` | `service/task_polling.go` |
| `buildBatchQueryRequest` | 批量查询（`fetchMode: batch`） | `BatchQueryContext` | `RequestDescriptor` | 同上 |
| `parseTaskResult` | 解析查询响应 | `TaskQueryContext, body, headers` | `NormalizedTaskResult` | 同上 |
| `parseBatchResult` | 解析批量查询响应 | `BatchQueryContext` | `NormalizedTaskResult[]` | 同上 |
| `extractUsage` / `extractUsageOnSubmit` / `extractUsageOnComplete` | 提取用量（计费输入） | 上下文 + 任务数据 | `Record<string, number>` | `service/task_billing.go` |
| `listArtifacts` | 列举产物（视频/图片） | task | `TaskArtifact[]` | `service/task_artifact_store.go` |
| `buildContentRequest` | 构造产物下载请求 | `DriverContext + artifactKey` | `RequestDescriptor` | 同上 |
| `renderers.<protocol>` | 协议响应渲染 | 上下文 | 响应体 | `relay/plugin_protocol.go` |
| `login` / `refresh` / `revoke` | 凭证生命周期 | `PluginLoginContext` 等 | 凭证 | `service/provider_plugin_login.go` |
| `balance` | 渠道余额查询 | `CredentialHookContext` | 余额 | `service/provider_plugin_balance.go` |
| `scheduled` | 定时维护 | 上下文 | 无 | `service/provider_plugin_scheduled.go` |
| `convertRequest` / `prepareRequest` | 协议转换与参数准备 | 请求体 | 改写后请求 | `pluginkit/engine.go` |

内置插件共 **17 个**（`plugins/tasks/`）：`alibaba`、`auto-reasoning`、`content-moderation`、`doubao`、`google`、`hailuo`、`image-compress`、`jimeng`、`kling`、`param-override`、`request-filter`、`request-redact`、`sora`、`sunoapi`、`vertex-ai`、`vidu`、`xai`。其中 `auto-reasoning`/`content-moderation`/`image-compress`/`param-override`/`request-filter`/`request-redact` 属请求处理类，其余为厂商驱动类。

### 2.2 请求处理部分（4 stage + 3 辅助）

| Stage/Hook | 运行次数 | 可读 | 可写效果 |
|---|---|---|---|
| `ingress` | 每请求一次，解析与估价前 | 客户端 body | `json.patch`、`media.text` |
| `request` | 每次渠道尝试一次，模型映射后 | 客户端请求 | `reasoning.set` |
| `outbound` | 每次渠道尝试一次，参数覆盖前 | 上游 body | `json.patch`、`header.patch`、`media.reencode`、`media.text` |
| `egress` | 每次渠道尝试一次，参数覆盖后 | 最终 body | 只读 |
| `reply` | 响应写回后 | 响应体 | 校验/拦截 |
| `report` | 请求完全结束 | 全量记录 | 上报 |
| `scope` | 声明适用模型/渠道类型 | — | 管理员一次性确认 |

## 三、映射到新 Hook 体系

标记：**等价** = 新 Hook 语义可直接承接；**增强** = 需扩展输入输出或执行位置；**新建** = 现无对应能力。

### 3.1 请求阶段

| 新 Hook（阶段 7.5 要求） | 旧机制对应 | 判定 | 说明 |
|---|---|---|---|
| 入站前（pre-ingress） | — | **新建** | 现无「解析前」钩子；`ingress` 已有但需 body 可读 |
| 鉴权前 | 中间件顺序（`TokenAuth` 之前） | **新建** | 现只能靠中间件硬编码位置 |
| 鉴权后 | `TokenAuth` 之后无钩子 | **新建** | 需要用户/令牌上下文注入能力 |
| 令牌校验后 | `TokenAuth` 内部逻辑 | **增强** | 现无「校验通过后」回调 |
| 配额检查前 | `PrepareRequestBilling` 前 | **增强** | `ingress` 可部分替代（改 body 影响估价） |
| 请求体改写 | `ingress`（`json.patch`） | **等价** | 已有，需补「禁止改 model/stream」约束 |
| 模型名映射 | `model_mapping` + `ratio_setting` | **增强** | 现为静态表；新 Hook 需支持动态决策 |
| 渠道选择前 | `filterAbilitiesByConstraints` | **增强** | 现为固定约束过滤器；新 Hook 可替换算法 |
| 渠道选择后 | `SetupContextForSelectedChannel` 后无钩子 | **新建** | 需暴露渠道上下文供改写 |
| 转发前（URL/Header/Body） | `outbound` + 渠道 `param_override` | **等价** | 执行顺序需明确：插件 → 参数覆盖 |
| 失败重试决策 | `service.DecideRelayRetry` | **增强** | 现为内置策略；新 Hook 可短路 |
| 限流/熔断/风控决策 | `middleware/rate-limit.go` 等 | **新建** | 现为固定实现（固定窗口 + 内存/Redis） |

### 3.2 响应阶段

| 新 Hook | 旧机制 | 判定 | 说明 |
|---|---|---|---|
| 响应头改写 | — | **新建** | 现无 |
| 响应体改写 | `reply`（只校验不改写） | **增强** | 需允许改写并保持流式语义 |
| SSE 分片处理 | `egress` 只读 + `parseSubmitEvent` | **增强** | 现逐帧解析仅限提交侧 |
| 计费计算前 | `extractUsage*` | **等价** | 已可注入用量 |
| 计费计算后 | `tiered_settle.go` 内置 | **新建** | 现只能改输入，不能改结果 |
| 日志落库前 | `RecordLog` 直写 | **新建** | 现无拦截点，日志同步落库 |
| 响应出站前 | `reply` | **增强** | 需覆盖非流式/流式统一出口 |

### 3.3 系统阶段

| 新 Hook | 旧机制 | 判定 | 说明 |
|---|---|---|---|
| 渠道健康检查 | `service/channel.go` 定时测试 | **新建** | 现为内置定时任务，插件不可参与 |
| 定时任务注册 | `system_tasks` 表 + `service/system_task.go` | **增强** | 已有任务框架，需开放注册 API |
| 后台 Worker | `service/provider_plugin_scheduled.go` | **增强** | 已有 scheduled hook，需通用化 |
| 审计事件 | `audit_logs` + `RecordLogWithAdminInfo` | **增强** | 需开放订阅 |
| 自定义管理 API 路由 | `router/plugin-router.go`（声明式路由） | **等价** | 已有：插件可声明 `routes` 并注册到 Gin |
| 独立数据表声明与迁移 | `task_plugins` 单表存 JSON | **新建** | 现无 per-plugin schema/migration |
| 启动/停止钩子 | `jsplugin.Registry` 生命周期 | **增强** | 有 install/enable，无完整状态机 |

### 3.4 前端 UI 扩展

| 新能力（阶段 8.5） | 旧机制 | 判定 |
|---|---|---|
| 侧边栏菜单项注入 | 后台 `sidebar_modules` 配置（非插件） | **新建** |
| 整页路由注入 | 插件原生后端路由（无对应的前端页面） | **新建** |
| 仪表盘小组件 | — | **新建** |
| 设置页分区 | — | **新建** |
| 渠道/用户详情 Tab | 渠道「插件扩展」`channel-plugin-extensions.tsx`（半定制） | **增强** |
| 表格列与行操作 | — | **新建** |
| 批量操作 | — | **新建** |
| 全局通知/Toast/Modal API | — | **新建** |
| 主题/i18n 扩展 | `i18n` 静态词条（7 语言） | **新建** |
| Module Federation / iframe 双模式 | 内容页 `iframe` 嵌入（仅展示） | **新建** |

> 前端是最大空白：`web/src` 中不存在 `PluginSlot`、MF 配置或 postMessage 桥接（`iframe` 仅用于首页/关于页内容嵌入）。

## 四、迁移风险清单

| 风险 | 影响 | 缓解 |
|---|---|---|
| JS 插件资产无法在 WASM 运行时直接复用 | 17 个内置插件 + 第三方已发布插件需重写或加 JS→WASM 兼容层 | 阶段 7 决策：wasmtime 内置 JS 引擎（如 Javy/QuickJS-WASM）或保留 JS 运行时并行一个版本周期 |
| 协议 v1 的 `NativeRoute` 语义复杂（路径冲突、保留命名空间、`/{key}` 双地址） | 重写路由层易回归 | 以 `pluginkit` 的 `routing_contract_test.go`、`protocol_supports_contract_test.go` 作为一致性基线 |
| 计费表达式与用量 schema 强耦合（`u()` 引用） | 计费错误直接影响收入 | 阶段 7 保留 `billingexpr` 求值器，仅替换调用方 |
| 请求处理插件的执行顺序与「通道参数覆盖优先级」 | 顺序变化会改变计费与上游行为 | 映射表 3.1/3.2 的「等价/增强」判定须在阶段 7 逐条对齐后再实现 |
| `unsafe` 禁令与 wasmtime FFI | wasmtime 本身含 unsafe，但只在依赖内部 | 自研 crate 零 unsafe，依赖 unsafe 在 `cargo deny` 白名单登记 |

## 五、待阶段 7 决策的三个问题

1. **JS 兼容策略**：保留 `pluginkit` 协议 v1 的 JS 语义（迁移成本最低）还是定义 WIT 原生 ABI（性能最好但生态断裂）？
   - 建议：WIT 为主 ABI + 提供 `js-compat` 适配层（把 v1 的 manifest/hook 映射到 WIT 组件），双轨一个 minor 周期。
2. **插件路由归属**：插件的原生路由继续由宿主 Gin 注册（现状），还是由 Rust 网关在选路阶段直接匹配？
   - 建议：选路阶段匹配（可在 `Distribute` 之前短路），与现状行为一致且省一次中间件穿透。
3. **前端注入信任模型**：可信插件走 MF（同源）还是全部强制 iframe？
   - 建议：默认 iframe（安全），MF 需管理员显式开启 + 插件签名，与后端「原生动态库默认关闭」策略对齐。
