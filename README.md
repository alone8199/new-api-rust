# new-api-rust

原版 [QuantumNous/new-api](https://github.com/QuantumNous/new-api)（Go）的全量 Rust 重写版。后端、前端构建链路全部 Rust 化，前端采用早期的 Vite + React 实现，界面沿用原版 new-api 的设计与布局。**出厂版本不含插件系统，不加载任何插件。**

- ⚡ **更省更快**：内存约为 Go 版的 1/3，启动快约 100 倍（见下表）
- 📦 **部署简单**：单二进制 + 静态前端产物，单端口承载 API 与界面，零配置即可启动（SQLite）
- 🪶 **轻量前端**：Vite + React + Tailwind，构建产物 gzip 约 170 KB，无插件运行时与插件 UI

## 性能对比

同一容器、全新 SQLite、默认配置实测；对比对象为官方 Go release `v1.0.0-rc.52` 二进制：

| 指标 | Go v1.0.0-rc.52 | Rust 重写版 | 差异 |
| --- | --- | --- | --- |
| 空闲内存 RSS | 76.8 MB | **24.7 MB** | 低 68% |
| 负载峰值 RSS（3000 req / 64 并发） | 79.5 MB | **25.3 MB** | 低 68%，几乎不随并发增长 |
| 启动到可响应 | 1577 ms | **~15 ms** | 快约 100 倍 |
| 吞吐 `GET /api/status` | 4305 RPS | 3540 RPS | Go 领先 18%* |
| 延迟 p95 / p99 | 24.5 / 30.3 ms | 22.8 / 27.7 ms | 持平，Rust 尾部略优 |

\* 纯 API 场景 Go 略快（其对高频只读接口做了更激进的进程内缓存），但对 LLM 网关而言瓶颈永远是上游模型，该差距对生产无感知；Rust 无 GC 暂停，延迟尾部反而更稳定。

## 架构

```
frontend/          # 早期前端实现（Vite + React + Tailwind，产物由 Rust 后端静态托管）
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
    plugin/        # QuickJS 运行时（默认关闭，仅显式开启时进入启动流程）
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
| `PLUGIN_ENABLED` | `false` | 插件系统默认关闭；设为 `true` 才扫描并加载插件 |
| `RUST_LOG` | `info` | 日志级别 |

完整配置项见 `rust-backend/crates/config/src/lib.rs`。

## 插件（默认不启用）

出厂版本不加载任何插件，界面里也没有插件管理、插件菜单或插件设置入口。仓库中保留了 QuickJS 运行时代码，供需要时显式开启：

```bash
PLUGIN_ENABLED=true ./target/release/nac-server
```

开启后可自行准备插件目录（`PLUGIN_DIR` 指定，默认是 `./data/plugins`）。插件契约、host API 与示例见 [插件开发指南](docs/plugin-development.md)；早期示例插件已归档在 `_archive/plugins-samples/`，不属于出厂内容。

## 测试

```bash
cd rust-backend && cargo test --workspace   # 单元 + 集成测试
cd frontend && pnpm typecheck && pnpm build  # 前端类型检查 + 构建
```

## 许可

代码采用与原版 new-api 相同的开源协议（详见[原项目 LICENSE](https://github.com/QuantumNous/new-api)）。本仓库是对其的重写实现，前端 UI 与产品形态归原项目所有。
