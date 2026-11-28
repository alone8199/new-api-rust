//! 空宿主：没有插件时的默认实现。
//!
//! 热路径开销：`run` 直接返回 `Continue`（一次枚举构造），`has_hook` 返回 false。
//! 中继在调用前先查 `has_hook`，因此**未装插件时插件的接入成本为零**。

use async_trait::async_trait;

use crate::hooks::{Hook, HookContext, HookOutcome, PluginError};
use crate::PluginHost;

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopHost;

#[async_trait]
impl PluginHost for NoopHost {
    async fn run(&self, _hook: Hook, _ctx: HookContext) -> Result<HookOutcome, PluginError> {
        Ok(HookOutcome::Continue)
    }

    fn has_hook(&self, _hook: Hook) -> bool {
        false
    }

    fn plugin_count(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn always_continues() {
        let h = NoopHost;
        for hook in Hook::ALL {
            assert!(!h.has_hook(*hook));
            let out = h.run(*hook, HookContext::new("r")).await.unwrap();
            assert!(matches!(out, HookOutcome::Continue));
        }
        assert_eq!(h.plugin_count(), 0);
    }

    #[tokio::test]
    async fn run_or_continue_short_circuits_on_no_hook() {
        let h = NoopHost;
        let out = crate::run_or_continue(&h, Hook::RequestIngress, HookContext::new("r")).await;
        assert!(matches!(out, HookOutcome::Continue));
    }
}
