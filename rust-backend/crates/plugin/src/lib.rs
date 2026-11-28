//! `nac-plugin`：插件宿主接口与 Hook 契约。
//!
//! ## 本阶段（1–6）交付边界
//!
//! 插件**运行时**（JS 引擎、生命周期、权限、市场）属阶段 7。本 crate 在阶段 1–6
//! 只提供两样东西：
//!
//! 1. [`Hook`] 枚举——全部扩展点的**稳定标识**（字符串一经发布不可改名，插件清单依赖它）；
//! 2. [`PluginHost`] trait——中继链路调用插件的唯一入口。
//!
//! 这样 `nac-relay` 可以现在就接入 Hook 调用点，切换真实实现时**零业务代码改动**。
//! 默认实现 [`NoopHost`] 全部放行，热路径上是一次枚举判别 + 空返回，无堆分配。
//!
//! ## 运行时选型
//!
//! 按项目决策：**继续使用 JS 运行时（QuickJS），不引入 WASM**。好处是
//! 现存的 17 个内置插件与 `pluginkit/v1` 协议资产可直接复用，无需重写；
//! 沙箱强度由「独立 realm + 内存上限 + 超时中断 + 能力白名单」保证。

pub mod hooks;
pub mod runtime;
pub mod manifest;
pub mod manager;
pub mod noop;

pub use hooks::{Hook, HookContext, HookOutcome, PluginError};
pub use runtime::{HostBridge, HttpRequest, HttpResponse, PluginInstance};
pub use manifest::{Manifest, Permission as PluginPermission, UiExtension};
pub use manager::PluginManager;
pub use noop::NoopHost;

use async_trait::async_trait;

/// 插件宿主。所有 Hook 调用经此进入。
///
/// 实现方必须保证：
/// - **不 panic**：插件代码异常一律转为 [`HookOutcome::Skip`] 或 `Err`；
/// - **有超时**：单次调用不得超过配置的 `js_timeout_ms`；
/// - **可并发**：同一插件可能被多个请求同时调用。
#[async_trait]
pub trait PluginHost: Send + Sync + 'static {
    /// 执行某个 Hook。没有插件挂载该 Hook 时应**快速返回** `HookOutcome::Continue`。
    async fn run(&self, hook: Hook, ctx: HookContext) -> Result<HookOutcome, PluginError>;

    /// 当前是否有任何插件挂载了该 Hook。中继用它跳过不必要的上下文构造。
    fn has_hook(&self, hook: Hook) -> bool;

    /// 已加载插件数量（`/api/status` 展示）。
    fn plugin_count(&self) -> usize;

    /// 已加载插件的清单摘要，供前端「插件」页展示。
    ///
    /// 给默认空实现是刻意的：宿主实现可以只关心 Hook 执行而不提供清单
    /// （比如测试替身），不必被迫实现一堆返回空数组的方法。
    fn descriptors(&self) -> Vec<serde_json::Value> {
        Vec::new()
    }

    /// 插件运行实例（挂载了多少 Hook、最近一次调用是否成功）。
    fn instances(&self) -> Vec<serde_json::Value> {
        Vec::new()
    }
}

/// 便捷：Hook 未挂载时直接放行，避免每个调用点写 if。
pub async fn run_or_continue<H: PluginHost + ?Sized>(
    host: &H,
    hook: Hook,
    ctx: HookContext,
) -> HookOutcome {
    if !host.has_hook(hook) {
        return HookOutcome::Continue;
    }
    match host.run(hook, ctx).await {
        Ok(o) => o,
        Err(e) => {
            tracing::warn!(hook = hook.as_str(), error = %e, "Hook 执行失败，按跳过处理");
            HookOutcome::Skip
        }
    }
}
