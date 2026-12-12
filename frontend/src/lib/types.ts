/** 后端 DTO。字段与 `crates/api/src/views.rs` 一一对应，改后端记得同步这里。 */

// 分页信封定义在请求层（api.ts），页面按约定统一从 types 取，避免两处 import。
export type { Paged, PageQuery } from './api';

export type Role = number;
export const ROLE = { GUEST: 0, COMMON: 1, ADMIN: 10, ROOT: 100 } as const;

export interface User {
  id: number;
  username: string;
  display_name: string;
  role: Role;
  status: number;
  email: string;
  quota: number;
  used_quota: number;
  request_count: number;
  group: string;
  aff_code: string;
  aff_count: number;
  aff_quota: number;
  inviter_id: number;
  created_at: number;
  last_login_at: number;
  permissions: string[];
  has_password: boolean;
}

export interface Token {
  id: number;
  user_id: number;
  name: string;
  key: string;
  status: number;
  created_time: number;
  accessed_time: number;
  expired_time: number;
  remain_quota: number;
  unlimited_quota: boolean;
  used_quota: number;
  group: string;
  model_limits: string;
  model_limits_enabled: boolean;
  allow_ips: string;
  cross_group_retry: boolean;
}

export interface Channel {
  id: number;
  /** 后端字段名是 `type`（Rust `r#type`），JSON 里为 `type` */
  type: number;
  type_name: string;
  name: string;
  key_masked: string;
  key_count: number;
  status: number;
  weight: number;
  priority: number;
  base_url: string;
  models: string;
  group: string;
  model_mapping: string;
  tag: string;
  balance: number;
  used_quota: number;
  response_time: number;
  test_time: number;
  auto_ban: number;
  remark: string;
}

export interface LogRow {
  id: number;
  user_id: number;
  created_at: number;
  type: number;
  content: string;
  username: string;
  token_name: string;
  model_name: string;
  quota: number;
  prompt_tokens: number;
  completion_tokens: number;
  use_time: number;
  is_stream: boolean;
  channel_id: number;
  channel_name: string;
  token_id: number;
  group: string;
  ip: string;
  request_id: string;
  other: string;
}

export interface ModelMeta {
  id: number;
  model_name: string;
  ratio: number;
  completion_ratio: number;
  by_times: boolean;
  price_per_time: number;
  groups: string;
  description: string;
  status: number;
  created_time: number;
}

/** `/api/models` 列表项：价格已由后端换算成「美元 / 百万 token」，前端不再做除法。 */
export interface PublicModel {
  model_name: string;
  ratio: number;
  completion_ratio: number;
  by_times: boolean;
  price_per_time: number;
  prompt_usd_per_million: number;
  completion_usd_per_million: number;
  groups: string;
  description: string;
  status: number;
}

export interface GroupRatio {
  id: number;
  group_name: string;
  ratio: number;
  models: string;
  is_default: boolean;
  sort: number;
  description: string;
}

export interface Redemption {
  id: number;
  user_id: number;
  key: string;
  status: number;
  name: string;
  quota: number;
  created_time: number;
  redeemed_time: number;
  expired_time: number;
}

export interface TopUp {
  id: number;
  user_id: number;
  /** 到账额度（quota） */
  amount: number;
  /** 实付金额（美元） */
  money: number;
  trade_no: string;
  payment_method: string;
  payment_provider: string;
  create_time: number;
  complete_time: number;
  status: number;
}

export interface AuditRow {
  id: number;
  actor_id: number;
  actor_name: string;
  action: string;
  target_type: string;
  target_id: string;
  detail: string;
  success: boolean;
  ip: string;
  created_at: number;
}

/** 管理端概览。字段与 `admin::dashboard` 的响应逐项对应。 */
export interface Dashboard {
  stats: {
    users: number;
    channels: number;
    tokens: number;
    today_requests: number;
    today_quota: number;
    total_quota_balance: number;
  };
  channel_health: {
    enabled: number;
    manual_disabled: number;
    auto_disabled: number;
    breaker_open: number;
  };
  /** 近 7 天按天聚合 */
  timeseries: Array<{ ts: number; requests: number; quota: number }>;
  by_model: Array<{ model: string; requests: number; quota: number }>;
  top_users: Array<{ username: string; quota: number }>;
  user_growth: Array<{ ts: number; new_users: number }>;
}

export interface SiteStatus {
  initialized: boolean;
  user_count: number;
  site_name: string;
  logo: string;
  footer: string;
  notice: string;
  register_enabled: boolean;
  email_verification_enabled: boolean;
  password_login_enabled: boolean;
  topup_enabled: boolean;
  redemption_enabled: boolean;
  announcement_count: number;
  version: string;
  server_time: number;
  quota_per_unit: number;
  uptime_secs: number;
  plugin_count: number;
}

export interface Monitor {
  uptime_secs: number;
  host: {
    load1: number;
    load5: number;
    load15: number;
    mem_total_kb: number;
    mem_available_kb: number;
    cpu_total_jiffies: number;
    cpu_idle_jiffies: number;
  };
  process: { rss_kb: number; threads: number };
  db: { pool_size: number; pool_idle: number; pool_max: number };
  channels: { total: number; enabled: number; disabled: number; breaker_open: number };
  cache: string;
  plugins: number;
  metrics_series: number;
}

export interface LogStat {
  quota: number;
  rpm: number;
  tpm: number;
  count: number;
}

export interface ChannelHealthRow {
  channel_id: number;
  consecutive_failures: number;
  total_failures: number;
  open: boolean;
  remaining_cooldown_secs: number;
  last_error: string;
}

/** 令牌状态 */
export const TOKEN_STATUS = { ENABLED: 1, DISABLED: 2, EXPIRED: 3, EXHAUSTED: 4 } as const;
/** 渠道状态 */
export const CHANNEL_STATUS = { ENABLED: 1, DISABLED: 2, AUTO_DISABLED: 3 } as const;
/** 日志类型 */
export const LOG_TYPE: Record<number, string> = {
  0: '全部',
  1: '充值',
  2: '消费',
  3: '管理',
  4: '系统',
  5: '测试',
  6: '退款',
  7: '邀请返利',
};

/** 订单状态 */
export const TOPUP_STATUS = { PENDING: 1, SUCCESS: 2, FAILED: 3, EXPIRED: 4 } as const;
export const TOPUP_LABEL: Record<number, string> = {
  1: '待支付',
  2: '已到账',
  3: '支付失败',
  4: '已过期',
};

/** 兑换码状态。作废复用「已过期」状态，因此没有独立的 VOIDED。 */
export const REDEMPTION_STATUS = { UNUSED: 1, USED: 2, EXPIRED: 3 } as const;
export const REDEMPTION_LABEL: Record<number, string> = {
  1: '未使用',
  2: '已使用',
  3: '已过期 / 作废',
};
