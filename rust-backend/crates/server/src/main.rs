//! `nac-server`：进程入口。装配依赖 → 启动 HTTP → 优雅退出。
//!
//! 启动顺序刻意固定为「配置 → 日志 → 存储 → 缓存 → 内存视图 → HTTP」，
//! 任何一步失败都在监听端口之前退出，避免出现「端口通但功能残缺」的半死状态。

mod bootstrap;

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use nac_api::{build_router, AppState};
use nac_auth::{jwt::TokenKind, JwtManager};
use nac_billing::engine::BillingConfig;
use nac_billing::price::PriceTable;
use nac_billing::BillingEngine;
use nac_channel::{AbilityIndex, ChannelSelector, CircuitBreaker};
use nac_config::{load, Config};
use nac_observability::init_tracing;
use nac_plugin::{NoopHost, PluginManager};
use nac_relay::{ChannelCache, RelayService, UpstreamClient};
use nac_storage::{build_cache, Database, LogSink, Store};

#[tokio::main]
async fn main() -> Result<()> {
    let cfg = load().context("加载配置失败")?;
    init_tracing(&cfg.log);
    print_banner(&cfg);

    for w in cfg.sanity_warnings() {
        tracing::warn!("配置检查: {w}");
    }

    // ---- 存储 ----
    let db = Database::connect(&cfg.database)
        .await
        .context("连接数据库失败")?;
    db.migrate().await.context("执行数据库迁移失败")?;
    tracing::info!(kind = ?db.kind(), "数据库就绪");

    let cache = build_cache(&cfg.redis.url, cfg.redis.pool_size, &cfg.redis.prefix).await;
    tracing::info!(backend = cache.backend_name(), "缓存就绪");

    let store = Store::new(db, cache);

    bootstrap::run(&store).await.context("初始化种子数据失败")?;

    // ---- 内存视图 ----
    let prices = Arc::new(PriceTable::new(cfg.billing.quota_per_unit));
    let billing = Arc::new(BillingEngine::new(
        prices.clone(),
        BillingConfig {
            cache_discount_ratio: cfg.billing.cache_discount_ratio,
            pre_consume_ratio: cfg.billing.pre_consume_ratio,
        },
    ));

    let index = Arc::new(AbilityIndex::new());
    // 连续 5 次失败熔断，冷却 30s 后半开。原项目是「一次失败永久禁用」，
    // 一次上游抖动就会把所有渠道打死，必须人工逐个恢复。
    let breaker = Arc::new(CircuitBreaker::new(5, 30));
    let selector = Arc::new(ChannelSelector::new(index.clone(), breaker));

    let channels = Arc::new(ChannelCache::new());

    // ---- 中继 ----
    let client = Arc::new(UpstreamClient::new(&cfg.relay)?);
    let logs = Arc::new(LogSink::spawn(
        store.clone(),
        // 队列容量 = 单批 20 倍，可吸收 20 个批次的瞬时峰值
        (cfg.database.log_batch_size.max(1)) * 20,
        cfg.database.log_batch_size.max(1),
        cfg.database.log_batch_interval_ms.max(50),
    ));

    // 插件宿主：配置开启时扫描目录加载真实插件，关闭时用空实现（热路径零成本）。
    //
    // 为什么进程内只留一份 `Arc<dyn PluginHost>`：`nac-relay` 拿的是 trait 对象，
    // 它不该知道底下是「没有插件」还是「十个 JS 插件」。
    //
    // JWT 在插件加载前就绪：`host.api` 内部桥需要它现铸 root 令牌。
    let jwt = JwtManager::new(
        cfg.security.session_secret.expose(),
        cfg.security.session_ttl_secs,
    );
    let plugin_manager: Option<Arc<PluginManager>> = if cfg.plugin.enabled {
        let mgr = Arc::new(PluginManager::load_all(&cfg.plugin.dir, store.clone()));
        // 恢复上次的停用状态：停用列表持久化在 options 表里，
        // 不注入的话每次重启都会把所有插件重新打开（用户会以为「停用没生效」）。
        let disabled: Vec<String> = match store.get_option("plugin_disabled").await {
            Ok(Some(raw)) => serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default(),
            _ => Vec::new(),
        };
        if !disabled.is_empty() {
            tracing::info!(count = disabled.len(), "恢复插件停用状态");
            mgr.set_disabled_ids(disabled);
        }
        // 内部 API 桥：插件凭 `admin:api` 权限以 root 身份调用本机端点
        // （登录注册 / 用户管理 / 渠道管理……全部走宿主现成实现）。
        // 每次调用现铸短时效令牌，进程里不落长期凭证。
        let jwt_for_plugins = jwt.clone();
        let store_for_plugins = store.clone();
        mgr.set_api_access(
            format!("http://127.0.0.1:{}", cfg.server.port),
            Arc::new(move || {
                let jwt = jwt_for_plugins.clone();
                let store = store_for_plugins.clone();
                // 插件线程是同步上下文，用临时 runtime 等一次查询
                std::thread::scope(|s| {
                    s.spawn(move || {
                        tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .ok()?
                            .block_on(async {
                                // root 是 1 号用户；查不到就铸不出来
                                let user = store.find_user_by_id(1).await.ok().flatten()?;
                                Some(jwt.issue(user.id, user.role, user.auth_version, TokenKind::Access))
                            })
                    }).join().ok().flatten()
                })
            }),
        );
        let n = nac_plugin::PluginHost::plugin_count(mgr.as_ref());
        tracing::info!(count = n, dir = %cfg.plugin.dir, "插件已扫描");
        Some(mgr)
    } else {
        None
    };
    let plugins: Arc<dyn nac_plugin::PluginHost> = match &plugin_manager {
        Some(m) => m.clone(),
        None => Arc::new(NoopHost),
    };

    let relay = Arc::new(RelayService {
        client,
        selector: selector.clone(),
        billing: billing.clone(),
        store: store.clone(),
        plugins: plugins.clone(),
        logs: logs.clone(),
        channels: channels.clone(),
        sse_idle_timeout: Duration::from_secs(cfg.relay.sse_idle_timeout_secs.max(1)),
        max_retries: cfg.relay.max_retries,
        passthrough_error: cfg.relay.passthrough_error_body,
    });

    // jwt 已在插件宿主装配前创建（见上），这里直接复用。

    let state = Arc::new(AppState {
        config: Arc::new(cfg.clone()),
        store: store.clone(),
        jwt,
        billing,
        selector,
        channels,
        relay,
        plugins,
        plugin_manager,
        started_at: nac_core::types::now_ts(),
    });

    // 预热：价格表 / 渠道缓存 / 能力索引。缺这一步首个请求会打到空索引上。
    nac_api::handlers::settings::reload_runtime_settings(&state).await;

    let app = build_router(state.clone());
    tracing::info!("路由装配完成");

    // ---- 监听 ----
    let addr = format!("{}:{}", cfg.server.host, cfg.server.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("监听 {addr} 失败"))?;
    tracing::info!(%addr, "HTTP 服务已启动");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(cfg.server.shutdown_grace_secs))
        .await
        .context("HTTP 服务异常退出")?;

    // 让日志队列把剩余批次刷完，避免丢最后几条消费日志
    logs.shutdown().await;
    tracing::info!("已优雅退出");
    Ok(())
}

fn print_banner(cfg: &Config) {
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        db = ?nac_config::DbKind::from_dsn(&cfg.database.dsn),
        redis = if cfg.redis.url.is_empty() { "off" } else { "on" },
        plugins = cfg.plugin.enabled,
        "new-api (Rust) 启动中"
    );
}

/// 等待 SIGINT / SIGTERM（Unix），给在途请求留出 `grace` 秒排空。
async fn shutdown_signal(grace_secs: u64) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                tracing::error!(error = %e, "注册 SIGTERM 处理失败");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("收到 SIGINT，开始优雅退出"),
        _ = terminate => tracing::info!("收到 SIGTERM，开始优雅退出"),
    }

    // 给 axum 的连接排空留时间；容器里通常 30s 后 SIGKILL
    tokio::time::sleep(Duration::from_secs(grace_secs.min(30))).await;
}
