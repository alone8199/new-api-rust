//! 首次启动引导：建 root 账号、灌默认设置、建默认分组。
//!
//! 原则：**只补缺，不覆盖**。已存在的用户/设置一律不动，因此本模块可以在每次
//! 启动时无条件执行（幂等），也允许从旧库升级后直接跑。

use anyhow::Result;
use nac_auth::password;
use nac_core::constant::{role, status};
use nac_core::model::{GroupRatio, OptionItem, User};
use nac_core::types::{generate_aff_code, now_ts};
use nac_storage::Store;

/// 默认系统设置。键名与原项目 `options` 表完全一致，前端设置页可直接复用。
const DEFAULT_OPTIONS: &[(&str, &str)] = &[
    // 站点
    ("SystemName", "New API"),
    ("Logo", ""),
    ("Footer", ""),
    ("ServerAddress", ""),
    // 注册与账号
    ("register_enabled", "true"),
    ("email_verification_enabled", "false"),
    ("password_login_enabled", "true"),
    ("password_register_enabled", "true"),
    ("quota_for_new_user", "0"),
    ("default_group", "default"),
    ("aff_reward_ratio", "0"),
    // 计费
    ("quota_per_unit", "500000"),
    ("display_in_currency", "true"),
    ("pre_consume_enabled", "true"),
    // 中继
    ("retry_times", "2"),
    ("stream_cache_timeout", "60"),
    // 功能开关
    ("topup_enabled", "false"),
    ("redemption_enabled", "true"),
    ("channel_test_enabled", "true"),
    ("debug_enabled", "false"),
];

/// 默认分组。`default` 必须是 1.0 且标记为默认分组，否则新用户无路由可用。
const DEFAULT_GROUPS: &[(&str, f64, &str)] = &[
    ("default", 1.0, "默认分组"),
    ("vip", 0.8, "高用量折扣分组"),
    ("svip", 0.6, "企业客户分组"),
];

pub async fn run(store: &Store) -> Result<()> {
    seed_options(store).await?;
    seed_groups(store).await?;
    seed_root(store).await?;
    Ok(())
}

async fn seed_options(store: &Store) -> Result<()> {
    let mut pending = Vec::new();
    for (k, v) in DEFAULT_OPTIONS {
        if store.get_option(k).await?.is_none() {
            pending.push(OptionItem {
                key: (*k).to_string(),
                value: (*v).to_string(),
            });
        }
    }
    if pending.is_empty() {
        return Ok(());
    }
    let n = pending.len();
    store.set_options(&pending).await?;
    tracing::info!(count = n, "已写入默认系统设置");
    Ok(())
}

async fn seed_groups(store: &Store) -> Result<()> {
    let existing = store.list_groups().await?;
    let names: Vec<&str> = existing.iter().map(|g| g.group_name.as_str()).collect();
    let mut created = 0;
    for (idx, (name, ratio, desc)) in DEFAULT_GROUPS.iter().enumerate() {
        if names.contains(name) {
            continue;
        }
        store
            .upsert_group(&GroupRatio {
                id: 0,
                group_name: (*name).to_string(),
                ratio: *ratio,
                models: String::new(),
                is_default: if *name == "default" { 1 } else { 0 },
                sort: idx as i32,
                description: (*desc).to_string(),
            })
            .await?;
        created += 1;
    }
    if created > 0 {
        tracing::info!(count = created, "已创建默认分组");
    }
    Ok(())
}

/// 建 root 账号。密码来源优先级：`NAC_ROOT_PASSWORD` 环境变量 > 随机生成并打印一次。
async fn seed_root(store: &Store) -> Result<()> {
    // 已有任一 root 就不再建（升级场景不能凭空多出管理员）
    if store.find_user_by_username("root").await?.is_some() {
        return Ok(());
    }
    let total = store.user_count().await.unwrap_or(0);
    if total > 0 {
        // 老库有用户但没有 root：不自动提权，交管理员自己处理
        tracing::warn!("检测到已有用户但无 root 账号，跳过初始化，请手动提升某个账号为 root");
        return Ok(());
    }

    let (pwd, generated) = match std::env::var("NAC_ROOT_PASSWORD") {
        Ok(v) if v.len() >= 8 => (v, false),
        _ => (random_password(), true),
    };

    let user = User {
        username: "root".to_string(),
        password: password::hash_password(&pwd)?,
        display_name: "Root".to_string(),
        role: role::ROOT,
        status: status::ENABLED,
        email: String::new(),
        quota: 0,
        group: "default".to_string(),
        aff_code: generate_aff_code(),
        created_at: now_ts(),
        ..Default::default()
    };
    let id = store.create_user(&user).await?;
    if generated {
        // 只在生成时打印一次，且用醒目标记——这是唯一一次能看到明文的时机
        tracing::warn!("==============================================");
        tracing::warn!("  初始管理员账号: root");
        tracing::warn!("  初始密码: {pwd}");
        tracing::warn!("  请登录后立即修改；也可用 NAC_ROOT_PASSWORD 指定");
        tracing::warn!("==============================================");
    } else {
        tracing::info!(user_id = id, "已创建 root 账号（密码来自 NAC_ROOT_PASSWORD）");
    }
    Ok(())
}

fn random_password() -> String {
    use rand::Rng;
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..16)
        .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
        .collect()
}
