# new-api-rust

原版 [QuantumNous/new-api](https://github.com/QuantumNous/new-api)（Go）的全量 Rust 重写版，界面像素级对齐原版，后端 + 前端构建链路全部 Rust 化，并内置 QuickJS 插件系统。

## 架构

```
frontend/          # 原版 React 前端（rsbuild 构建，产物由 Rust 后端静态托管）
rust-backend/      # Rust workspace（11 crates）
  crates/
    server/        # 可执行入口：axum HTTP 服务 + SPA 托管
    api/           # REST API、鉴权中间件、兼容层
    auth/          # JWT / 会话 / 密码 / 权限
    storage/       # SQLite/MySQL/Postgres 仓储
    core/          # 类型、错误、模型
    channel/       # 渠道适配器 / 选择器 / 健康检查
    relay/         # OpenAI/Anthropic/Gemini 等 LLM 中转
    billing/       # 计费引擎 / 价格表
    plugin/        # QuickJS 插件运行时（沙箱、UI 扩展、onRequest RPC）
    config/        # TOML + 环境变量配置
    observability/ # 日志 / 审计
```

## 特性

- **与原版界面一致**：前端沿用原版 React 应用，交互/布局像素级对齐。
- **插件系统（QuickJS 沙箱）**：8 类 UI 扩展点——`sidebar_item` / `page` / `slot` / `widget` / `header_item` / `user_menu_item` / `settings_section` / `style`；插件后端 `onRequest` RPC 由宿主代发鉴权（插件令牌不出宿主）。
- **单二进制部署**：`nac-server` 单进程同时服务 API 与前端静态产物，启动 ~15ms，空载 RSS ~25MB（对比原版 Go：启动 1.6s、RSS ~77MB，见 [性能对比](docs/phase7/性能对比.md)）。
- **零配置启动**：默认 SQLite（`sqlite://new-api.db?mode=rwc`），可用 `SQL_DSN` 切换 MySQL/Postgres。

## 快速开始

```bash
# 构建前端
cd frontend && pnpm install && pnpm build

# 构建 Rust 后端
cd rust-backend && cargo build --release

# 运行（单端口 3000：API + 前端）
export NAC_STATIC_DIR=$(pwd)/../frontend/dist
../rust-backend/target/release/nac-server
```

环境变量：`PORT`（默认 3000）、`SQL_DSN`、`NAC_STATIC_DIR`、`RUST_LOG`、完整清单见 `rust-backend/crates/config/src/lib.rs`。

## 插件开发

示例插件在 `rust-backend/data/plugins/hello-dashboard/`，插件契约文档见 [docs/phase7/插件API.md](docs/phase7/插件API.md)。

## 文档

- [性能对比（Rust vs Go）](docs/phase7/性能对比.md)
- [插件 API 契约](docs/phase7/插件API.md)
- 各阶段实施记录：`docs/phase0` ~ `docs/phase7`

## 测试

```bash
cd rust-backend && cargo test --workspace
cd frontend && pnpm lint && pnpm build
```
