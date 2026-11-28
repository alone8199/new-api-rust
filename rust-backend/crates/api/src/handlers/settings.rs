//! 运行时设置热重载。
//!
//! 管理端改完 `options` / `models` / `groups` 后调用这里，把 DB 里的配置
//! 推回内存中的价格表、能力索引与渠道缓存。**不重启进程**即可生效。
//!
//! 设计取向：
//! - 全部走「先读库、再整表替换」，失败只记日志不回滚——DB 是唯一事实源，
//!   下一次变更会重新对齐；把错误抛给管理端只会让它卡在半更新的状态；
//! - 各子项独立刷新，某一项失败不影响其它项。

use std::sync::Arc;

use nac_billing::price::ModelPrice;
use nac_core::constant::DEFAULT_QUOTA_PER_UNIT;

use crate::state::AppState;

/// 全量重载：价格（含每美元 quota + 模型倍率 + 分组倍率）→ 渠道缓存 → 能力索引。
pub async fn reload_runtime_settings(state: &Arc<AppState>) {
    reload_prices(state).await;
    reload_channels(state).await;
    reload_abilities(state).await;
}

/// 只重载价格表。
pub async fn reload_prices(state: &Arc<AppState>) {
    let unit = state
        .store
        .get_option_f64("quota_per_unit", DEFAULT_QUOTA_PER_UNIT)
        .await;
    let prices = state.billing.prices();
    prices.set_quota_per_unit(unit);

    match state.store.list_models("").await {
        Ok(rows) => {
            let items: Vec<ModelPrice> = rows
                .iter()
                .filter(|m| m.status == 1)
                .map(|m| ModelPrice {
                    model: m.model_name.clone(),
                    ratio: if m.ratio > 0.0 { m.ratio } else { 1.0 },
                    completion_ratio: if m.completion_ratio > 0.0 {
                        m.completion_ratio
                    } else {
                        1.0
                    },
                    by_times: m.by_times != 0,
                    price_per_time: m.price_per_time.max(0.0),
                })
                .collect();
            prices.reload_models(items);
        }
        Err(e) => tracing::error!(error = %e, "重载模型价格失败，沿用旧表"),
    }

    match state.store.list_groups().await {
        Ok(rows) => {
            let items: Vec<(String, f64)> = rows
                .iter()
                .map(|g| (g.group_name.clone(), g.ratio))
                .collect();
            prices.reload_groups(items);
        }
        Err(e) => tracing::error!(error = %e, "重载分组倍率失败，沿用旧表"),
    }

    tracing::info!(
        models = prices.model_count(),
        groups = prices.group_count(),
        quota_per_unit = unit,
        "价格表已热重载"
    );
}

/// 只重载渠道实体缓存（停用的渠道仍加载，供管理端查看；选路由 abilities 控制）。
pub async fn reload_channels(state: &Arc<AppState>) {
    match state.store.load_enabled_channels().await {
        Ok(list) => {
            state.channels.reload(list);
            tracing::info!(count = state.channels.len(), "渠道缓存已热重载");
        }
        Err(e) => tracing::error!(error = %e, "重载渠道缓存失败"),
    }
}

/// 重建能力索引。写路径已做差分，这里可以直接调用。
pub async fn reload_abilities(state: &Arc<AppState>) {
    if let Err(e) = state.store.rebuild_abilities().await {
        tracing::error!(error = %e, "重建能力表失败");
        return;
    }
    match state.store.load_abilities().await {
        Ok(abs) => {
            state.selector.index().reload(&abs);
            tracing::info!(rows = abs.len(), "能力索引已热重载");
        }
        Err(e) => tracing::error!(error = %e, "读取能力表失败"),
    }
}

/// 渠道变更后的轻量刷新：只更新受影响的那一条 + 能力索引。
///
/// 单渠道改动走这条路径，避免为一次改名去做全表重建。
pub async fn refresh_one_channel(state: &Arc<AppState>, channel_id: i64, removed: bool) {
    if removed {
        state.channels.remove(channel_id);
    } else {
        match state.store.find_channel_by_id(channel_id).await {
            Ok(Some(c)) => state.channels.put(c),
            Ok(None) => state.channels.remove(channel_id),
            Err(e) => tracing::warn!(error = %e, id = channel_id, "刷新渠道缓存失败"),
        }
    }
    reload_abilities(state).await;
}
