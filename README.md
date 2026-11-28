# new-api-rust

原版 [QuantumNous/new-api](https://github.com/QuantumNous/new-api)（Go）的全量 Rust 重写版。**界面与原版像素级一致**，后端 + 前端构建链路全部 Rust 化，并内置 QuickJS 沙箱插件系统。

- 🧩 **插件系统**：9 类 UI 扩展点（含界面魔改 `override`）+ 27 个请求链路 Hook + `host.api` 内部 API 桥，插件崩溃不影响宿主 → [插件开发指南](docs/plugin-development.md)
- ⚡ **更省更快**：内存约为 Go 版的 1/3，启动快约 100 倍（见下表）
- 📦 **部署简单**：单二进制 + 静态前端产物，单端口承载 API 与界面，零配置即可启动（SQLite）

## 性能对比

同一容器、全新 SQLite、默认配置实测；对比对象为官方 Go release `v1.0.0-rc.52` 二进制：

| 指标 | Go v1.0.0-rc.52 | Rust 重写版 | 差异 |
| --- | --- | --- | --- |
| 空闲内存 RSS | 76.8 MB | **24.7 MB** | 低 68% |
| 负载峰值 RSS（3000 req / 64 并发） | 79.5 MB | **25.3 MB** | 低 68%，几乎不随并发增长 |
| 启动到可响应 | 1577 ms | **~15 ms** | 快约 100 倍 |
| 吞吐 `GET /api/status` | 4305 RPS | 3540 RPS | Go 领先 18%* |
| 延迟 p95 / p99 | 24.5 / 30.3 ms | 22.8 / 27.7 ms | 持平，Rust 尾部略优 |
| 二进制体积（含前端） | 143.7 MB | 15.8 MB（前端 68 MB 静态托管） | — |

\* 纯 API 场景 Go 略快（其对高频只读接口做了更激进的进程内缓存），但对 LLM 网关而言瓶颈永远是上游模型，该差距对生产无感知；Rust 无 GC 暂停，延迟尾部反而更稳定。

## 架构

```
frontend/          # 原版 React 前端（rsbuild 构建，产物由 Rust 后端静态托管）
rust-backend/      # Rust workspace（11 crates）
  crates/
    server/        # 可执行入口：axum HTTP 服务 + SPA 托管
    api/           # REST API、鉴权中间件、兼容层
    auth/          # JWT / 会话 / 密码 / 权限
    storage/       # SQLite / MySQL / Postgres 仓储
    core/          # 类型、错误、模型
    channel/       # 渠道适配器 / 选择器 / 健康检查
    relay/         # OpenAI / Anthropic / Gemini 等 LLM 中转
    billing/       # 计费引擎 / 价格表
    plugin/        # QuickJS 插件运行时（沙箱、UI 扩展、onRequest RPC）
    config/        # TOML + 环境变量配置
    observability/ # 日志 / 审计
```

## 快速开始

```bash
# 1. 构建前端
cd frontend && pnpm install && pnpm build

# 2. 构建 Rust 后端
cd rust-backend && cargo build --release

# 3. 运行（单端口 3000：API + 前端）
export NAC_STATIC_DIR=$(pwd)/../frontend/dist
./target/release/nac-server
```

浏览器打开 `http://localhost:3000` 即可。

### 配置

| 环境变量 | 默认值 | 说明 |
| --- | --- | --- |
| `PORT` | `3000` | 监听端口 |
| `HOST` | `0.0.0.0` | 监听地址 |
| `SQL_DSN` | `sqlite://new-api.db?mode=rwc` | 数据库连接串（也支持 MySQL / Postgres） |
| `NAC_STATIC_DIR` | 无 | 前端构建产物目录（不设则只有 API） |
| `NAC_CONFIG` | 无 | TOML 配置文件路径（优先级：环境变量 > TOML > 默认值） |
| `RUST_LOG` | `info` | 日志级别 |

完整配置项见 `rust-backend/crates/config/src/lib.rs`。

## 插件

插件 = 一个目录 + `plugin.toml` 清单 + `plugin.js` 入口，放进 `data/plugins/` 即可加载。可以做：

- **界面扩展**（9 种）：侧边栏菜单项、整页应用、仪表盘卡片、顶栏按钮、头像菜单项、设置区块、具名插槽、注入样式、**`override` 魔改**（隐藏/替换/嵌入原版任意界面，按角色差异化显示）；
- **流量切面**（27 个 Hook）：请求改写、模型映射、渠道选择、计费调整、限流风控……
- **宿主 API 桥**（`host.api`）：插件以宿主身份调用本机全部端点（登录注册、用户、渠道……），理论上可以造一个「子 new-api」；
- **安全隔离**：QuickJS 沙箱（8MB 内存 / Hook 50ms 超时 / 中毒熔断），插件令牌不出宿主进程。

完整契约、API 参考、消息桥协议与示例代码见 👉 **[插件开发指南](docs/plugin-development.md)**。示例插件在 [`rust-backend/data/plugins/hello-dashboard/`](rust-backend/data/plugins/hello-dashboard/)，把基础 UI 扩展点全部演示了一遍；[`ui-surgeon/`](rust-backend/data/plugins/ui-surgeon/plugin.toml) 则演示界面魔改（override）、角色差异化与 `host.api`。

内置市场已收录实用插件（索引经 jsDelivr CDN 分发，国内直连可达）：

| 插件 | 说明 |
| --- | --- |
| **内容护栏** (`content-guard`) | 转发上游前自动脱敏对话中的敏感词（替换为 ███），带关键词管理页、命中审计与统计看板。源码：[new-api-plugins-market](https://github.com/alone8199/new-api-plugins-market) |

## 测试

```bash
cd rust-backend && cargo test --workspace   # 单元 + 集成测试
cd frontend && pnpm lint && pnpm build      # 前端 lint + 构建
```

## 许可

代码采用与原版 new-api 相同的开源协议（详见[原项目 LICENSE](https://github.com/QuantumNous/new-api)）。本仓库是对其的重写实现，前端 UI 与产品形态归原项目所有。
