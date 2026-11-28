-- ============================================================================
-- new-api-rust 初始 schema
-- 语法占位符由 nac-storage/src/schema.rs 按数据库方言替换：
--   {PK}      自增主键
--   {BOOL}    布尔
--   {REAL}    双精度浮点
--   {LONGTEXT} 大文本 / JSON
--   {TS}      Unix 秒时间戳（BIGINT）
-- 列名说明：`group`/`key` 是 SQL 保留字，落库改为 `group_name`/`token_key`/
-- `channel_key`，对外的 API JSON 字段名不变（仍为 group/key），映射见 schema-mapping.md。
-- ============================================================================

-- ---------------------------------------------------------------- 用户
CREATE TABLE IF NOT EXISTS users (
    id                {PK},
    username          VARCHAR(64)  NOT NULL DEFAULT '',
    password          VARCHAR(255) NOT NULL DEFAULT '',
    display_name      VARCHAR(64)  NOT NULL DEFAULT '',
    role              INT          NOT NULL DEFAULT 1,
    status            INT          NOT NULL DEFAULT 1,
    email             VARCHAR(128) NOT NULL DEFAULT '',
    quota             BIGINT       NOT NULL DEFAULT 0,
    used_quota        BIGINT       NOT NULL DEFAULT 0,
    request_count     INT          NOT NULL DEFAULT 0,
    group_name        VARCHAR(64)  NOT NULL DEFAULT 'default',
    aff_code          VARCHAR(32)  NOT NULL DEFAULT '',
    aff_count         INT          NOT NULL DEFAULT 0,
    aff_quota         BIGINT       NOT NULL DEFAULT 0,
    aff_history_quota BIGINT       NOT NULL DEFAULT 0,
    inviter_id        BIGINT       NOT NULL DEFAULT 0,
    github_id         VARCHAR(64)  NOT NULL DEFAULT '',
    oidc_id           VARCHAR(128) NOT NULL DEFAULT '',
    wechat_id         VARCHAR(64)  NOT NULL DEFAULT '',
    telegram_id       VARCHAR(64)  NOT NULL DEFAULT '',
    linux_do_id       VARCHAR(64)  NOT NULL DEFAULT '',
    access_token      VARCHAR(128),
    setting           {LONGTEXT},
    remark            VARCHAR(255) NOT NULL DEFAULT '',
    created_at        {TS}         NOT NULL DEFAULT 0,
    last_login_at     {TS}         NOT NULL DEFAULT 0,
    auth_version      INT          NOT NULL DEFAULT 0,
    admin_permissions {LONGTEXT},
    deleted_at        {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_users_username ON users (username);
CREATE INDEX IF NOT EXISTS idx_users_email ON users (email);
CREATE INDEX IF NOT EXISTS idx_users_aff_code ON users (aff_code);
CREATE INDEX IF NOT EXISTS idx_users_inviter ON users (inviter_id);
CREATE INDEX IF NOT EXISTS idx_users_deleted ON users (deleted_at);

-- ---------------------------------------------------------------- 令牌
CREATE TABLE IF NOT EXISTS tokens (
    id                    {PK},
    user_id               BIGINT       NOT NULL DEFAULT 0,
    token_key             VARCHAR(128) NOT NULL DEFAULT '',
    status                INT          NOT NULL DEFAULT 1,
    name                  VARCHAR(128) NOT NULL DEFAULT '',
    created_time          {TS}         NOT NULL DEFAULT 0,
    accessed_time         {TS}         NOT NULL DEFAULT 0,
    expired_time          {TS}         NOT NULL DEFAULT -1,
    remain_quota          BIGINT       NOT NULL DEFAULT 0,
    unlimited_quota       {BOOL}       NOT NULL DEFAULT {FALSE},
    model_limits_enabled  {BOOL}       NOT NULL DEFAULT {FALSE},
    model_limits          {LONGTEXT},
    allow_ips             {LONGTEXT},
    used_quota            BIGINT       NOT NULL DEFAULT 0,
    group_name            VARCHAR(64)  NOT NULL DEFAULT '',
    cross_group_retry     {BOOL}       NOT NULL DEFAULT {FALSE},
    auto_groups           {LONGTEXT},
    allow_user_quota_query {BOOL}      NOT NULL DEFAULT {FALSE},
    deleted_at            {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_tokens_key ON tokens (token_key);
CREATE INDEX IF NOT EXISTS idx_tokens_user ON tokens (user_id);
CREATE INDEX IF NOT EXISTS idx_tokens_status ON tokens (status);

-- ---------------------------------------------------------------- 渠道
CREATE TABLE IF NOT EXISTS channels (
    id                    {PK},
    type                  INT          NOT NULL DEFAULT 0,
    channel_key           {LONGTEXT},
    openai_organization   VARCHAR(128),
    test_model            VARCHAR(128),
    status                INT          NOT NULL DEFAULT 1,
    name                  VARCHAR(128) NOT NULL DEFAULT '',
    weight                BIGINT       NOT NULL DEFAULT 0,
    created_time          {TS}         NOT NULL DEFAULT 0,
    test_time             {TS}         NOT NULL DEFAULT 0,
    response_time         BIGINT       NOT NULL DEFAULT 0,
    base_url              VARCHAR(512),
    other                 {LONGTEXT},
    balance               {REAL}       NOT NULL DEFAULT 0,
    balance_updated_time  {TS}         NOT NULL DEFAULT 0,
    models                {LONGTEXT},
    group_name            VARCHAR(255) NOT NULL DEFAULT 'default',
    used_quota            BIGINT       NOT NULL DEFAULT 0,
    model_mapping         {LONGTEXT},
    status_code_mapping   {LONGTEXT},
    priority              BIGINT       NOT NULL DEFAULT 0,
    auto_ban              INT          NOT NULL DEFAULT 1,
    other_info            {LONGTEXT},
    tag                   VARCHAR(128),
    setting               {LONGTEXT},
    param_override        {LONGTEXT},
    header_override       {LONGTEXT},
    remark                VARCHAR(255),
    deleted_at            {TS}         NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_channels_status ON channels (status);
CREATE INDEX IF NOT EXISTS idx_channels_type ON channels (type);

-- ---------------------------------------------------------------- 能力索引
CREATE TABLE IF NOT EXISTS abilities (
    group_name VARCHAR(64)  NOT NULL DEFAULT '',
    model      VARCHAR(128) NOT NULL DEFAULT '',
    channel_id BIGINT       NOT NULL DEFAULT 0,
    enabled    {BOOL}       NOT NULL DEFAULT {TRUE},
    priority   BIGINT       NOT NULL DEFAULT 0,
    weight     BIGINT       NOT NULL DEFAULT 0,
    tag        VARCHAR(128)
);
CREATE INDEX IF NOT EXISTS idx_abilities_model ON abilities (model, group_name);

-- ---------------------------------------------------------------- 日志
CREATE TABLE IF NOT EXISTS logs (
    id                  {PK},
    user_id             BIGINT       NOT NULL DEFAULT 0,
    created_at          {TS}         NOT NULL DEFAULT 0,
    type                INT          NOT NULL DEFAULT 0,
    content             {LONGTEXT},
    username            VARCHAR(64)  NOT NULL DEFAULT '',
    token_name          VARCHAR(128) NOT NULL DEFAULT '',
    model_name          VARCHAR(128) NOT NULL DEFAULT '',
    quota               BIGINT       NOT NULL DEFAULT 0,
    prompt_tokens       INT          NOT NULL DEFAULT 0,
    completion_tokens   INT          NOT NULL DEFAULT 0,
    use_time            {REAL}       NOT NULL DEFAULT 0,
    is_stream           {BOOL}       NOT NULL DEFAULT {FALSE},
    channel_id          BIGINT       NOT NULL DEFAULT 0,
    channel_name        VARCHAR(128) NOT NULL DEFAULT '',
    token_id            BIGINT       NOT NULL DEFAULT 0,
    group_name          VARCHAR(64)  NOT NULL DEFAULT '',
    ip                  VARCHAR(64)  NOT NULL DEFAULT '',
    request_id          VARCHAR(64)  NOT NULL DEFAULT '',
    upstream_request_id VARCHAR(64)  NOT NULL DEFAULT '',
    other               {LONGTEXT}
);
CREATE INDEX IF NOT EXISTS idx_logs_user_created ON logs (user_id, created_at);
CREATE INDEX IF NOT EXISTS idx_logs_created ON logs (created_at);
CREATE INDEX IF NOT EXISTS idx_logs_type ON logs (type);
CREATE INDEX IF NOT EXISTS idx_logs_model ON logs (model_name);

-- ---------------------------------------------------------------- 系统设置
CREATE TABLE IF NOT EXISTS options (
    option_key   VARCHAR(128) NOT NULL,
    option_value {LONGTEXT}
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_options_key ON options (option_key);

-- ---------------------------------------------------------------- 兑换码
CREATE TABLE IF NOT EXISTS redemptions (
    id            {PK},
    user_id       BIGINT       NOT NULL DEFAULT 0,
    redemption_key VARCHAR(64) NOT NULL DEFAULT '',
    status        INT          NOT NULL DEFAULT 1,
    name          VARCHAR(128) NOT NULL DEFAULT '',
    quota         BIGINT       NOT NULL DEFAULT 0,
    created_time  {TS}         NOT NULL DEFAULT 0,
    redeemed_time {TS}         NOT NULL DEFAULT 0,
    count         INT          NOT NULL DEFAULT 0,
    used_user_id  BIGINT       NOT NULL DEFAULT 0,
    expired_time  {TS}         NOT NULL DEFAULT -1,
    deleted_at    {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_redemptions_key ON redemptions (redemption_key);
CREATE INDEX IF NOT EXISTS idx_redemptions_status ON redemptions (status);

-- ---------------------------------------------------------------- 充值订单
CREATE TABLE IF NOT EXISTS top_ups (
    id               {PK},
    user_id          BIGINT      NOT NULL DEFAULT 0,
    amount           BIGINT      NOT NULL DEFAULT 0,
    money            {REAL}      NOT NULL DEFAULT 0,
    trade_no         VARCHAR(128) NOT NULL DEFAULT '',
    payment_method   VARCHAR(32) NOT NULL DEFAULT '',
    payment_provider VARCHAR(32) NOT NULL DEFAULT '',
    create_time      {TS}        NOT NULL DEFAULT 0,
    complete_time    {TS}        NOT NULL DEFAULT 0,
    status           INT         NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS idx_topups_user ON top_ups (user_id);
CREATE UNIQUE INDEX IF NOT EXISTS uk_topups_trade_no ON top_ups (trade_no);
CREATE INDEX IF NOT EXISTS idx_topups_status ON top_ups (status);

-- ---------------------------------------------------------------- 模型元数据
CREATE TABLE IF NOT EXISTS models (
    id                {PK},
    model_name        VARCHAR(128) NOT NULL DEFAULT '',
    ratio             {REAL}       NOT NULL DEFAULT 1,
    completion_ratio  {REAL}       NOT NULL DEFAULT 1,
    by_times          {BOOL}       NOT NULL DEFAULT {FALSE},
    price_per_time    {REAL}       NOT NULL DEFAULT 0,
    group_names       {LONGTEXT},
    description       {LONGTEXT},
    vendor_id         BIGINT       NOT NULL DEFAULT 0,
    status            INT          NOT NULL DEFAULT 1,
    created_time      {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_models_name ON models (model_name);

-- ---------------------------------------------------------------- 供应商
CREATE TABLE IF NOT EXISTS vendors (
    id          {PK},
    name        VARCHAR(128) NOT NULL DEFAULT '',
    icon        VARCHAR(255),
    description {LONGTEXT},
    status      INT          NOT NULL DEFAULT 1,
    created_time {TS}        NOT NULL DEFAULT 0,
    sort        INT          NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_vendors_name ON vendors (name);

-- ---------------------------------------------------------------- 分组
CREATE TABLE IF NOT EXISTS groups (
    id          {PK},
    group_name  VARCHAR(64) NOT NULL DEFAULT '',
    ratio       {REAL}      NOT NULL DEFAULT 1,
    models      {LONGTEXT},
    is_default  {BOOL}      NOT NULL DEFAULT {FALSE},
    sort        INT         NOT NULL DEFAULT 0,
    description VARCHAR(255) NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_groups_name ON groups (group_name);

-- ---------------------------------------------------------------- 审计日志
CREATE TABLE IF NOT EXISTS audit_logs (
    id          {PK},
    created_at  {TS}         NOT NULL DEFAULT 0,
    actor_id    BIGINT       NOT NULL DEFAULT 0,
    actor_name  VARCHAR(64)  NOT NULL DEFAULT '',
    action      VARCHAR(64)  NOT NULL DEFAULT '',
    target_type VARCHAR(64)  NOT NULL DEFAULT '',
    target_id   VARCHAR(64)  NOT NULL DEFAULT '',
    detail      {LONGTEXT},
    ip          VARCHAR(64)  NOT NULL DEFAULT '',
    success     {BOOL}       NOT NULL DEFAULT {TRUE},
    error       VARCHAR(512) NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_logs (created_at);
CREATE INDEX IF NOT EXISTS idx_audit_actor ON audit_logs (actor_id);

-- ---------------------------------------------------------------- 会话
-- `sid` 是对外暴露的会话标识，前端拿它做多标签页同步与刷新时的归属校验；
-- `token_hash` 只存 refresh 凭证的哈希，绝不明文落库。
CREATE TABLE IF NOT EXISTS user_sessions (
    id             {PK},
    sid            VARCHAR(64)  NOT NULL DEFAULT '',
    user_id        BIGINT       NOT NULL DEFAULT 0,
    token_hash     VARCHAR(128) NOT NULL DEFAULT '',
    login_method   VARCHAR(32)  NOT NULL DEFAULT 'password',
    ip             VARCHAR(64)  NOT NULL DEFAULT '',
    user_agent     VARCHAR(512) NOT NULL DEFAULT '',
    created_at     {TS}         NOT NULL DEFAULT 0,
    last_active_at {TS}         NOT NULL DEFAULT 0,
    expires_at     {TS}         NOT NULL DEFAULT 0,
    revoked        {BOOL}       NOT NULL DEFAULT {FALSE}
);
CREATE INDEX IF NOT EXISTS idx_sessions_user ON user_sessions (user_id);
CREATE UNIQUE INDEX IF NOT EXISTS uk_sessions_hash ON user_sessions (token_hash);
CREATE UNIQUE INDEX IF NOT EXISTS uk_sessions_sid ON user_sessions (sid);

-- 兼容已存在的库：`CREATE TABLE IF NOT EXISTS` 不会补列，ALTER 失败（列已存在）
-- 由迁移器按 duplicate column 忽略。
ALTER TABLE user_sessions ADD COLUMN sid VARCHAR(64) NOT NULL DEFAULT '';
ALTER TABLE user_sessions ADD COLUMN login_method VARCHAR(32) NOT NULL DEFAULT 'password';
ALTER TABLE user_sessions ADD COLUMN last_active_at {TS} NOT NULL DEFAULT 0;

-- ---------------------------------------------------------------- 用户访问令牌
CREATE TABLE IF NOT EXISTS user_access_tokens (
    id          {PK},
    user_id     BIGINT       NOT NULL DEFAULT 0,
    name        VARCHAR(128) NOT NULL DEFAULT '',
    token_hash  VARCHAR(128) NOT NULL DEFAULT '',
    created_at  {TS}         NOT NULL DEFAULT 0,
    expires_at  {TS}         NOT NULL DEFAULT -1,
    last_used_at {TS}        NOT NULL DEFAULT 0,
    revoked     {BOOL}       NOT NULL DEFAULT {FALSE}
);
CREATE INDEX IF NOT EXISTS idx_uat_user ON user_access_tokens (user_id);
CREATE UNIQUE INDEX IF NOT EXISTS uk_uat_hash ON user_access_tokens (token_hash);

-- ---------------------------------------------------------------- 二步验证
CREATE TABLE IF NOT EXISTS two_fas (
    id          {PK},
    user_id     BIGINT       NOT NULL DEFAULT 0,
    secret      VARCHAR(128) NOT NULL DEFAULT '',
    enabled     {BOOL}       NOT NULL DEFAULT {FALSE},
    created_at  {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_twofa_user ON two_fas (user_id);

CREATE TABLE IF NOT EXISTS two_fa_backup_codes (
    id         {PK},
    user_id    BIGINT       NOT NULL DEFAULT 0,
    code_hash  VARCHAR(128) NOT NULL DEFAULT '',
    used       {BOOL}       NOT NULL DEFAULT {FALSE}
);
CREATE INDEX IF NOT EXISTS idx_backup_user ON two_fa_backup_codes (user_id);

-- ---------------------------------------------------------------- Passkey
CREATE TABLE IF NOT EXISTS passkey_credentials (
    id            {PK},
    user_id       BIGINT       NOT NULL DEFAULT 0,
    credential_id {LONGTEXT},
    public_key    {LONGTEXT},
    counter       BIGINT       NOT NULL DEFAULT 0,
    name          VARCHAR(128) NOT NULL DEFAULT '',
    created_at    {TS}         NOT NULL DEFAULT 0,
    last_used_at  {TS}         NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_passkey_user ON passkey_credentials (user_id);

-- ---------------------------------------------------------------- OAuth
CREATE TABLE IF NOT EXISTS user_oauth_bindings (
    id          {PK},
    user_id     BIGINT       NOT NULL DEFAULT 0,
    provider    VARCHAR(32)  NOT NULL DEFAULT '',
    provider_id VARCHAR(128) NOT NULL DEFAULT '',
    created_at  {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_oauth_provider ON user_oauth_bindings (provider, provider_id);

CREATE TABLE IF NOT EXISTS custom_oauth_providers (
    id             {PK},
    name           VARCHAR(64)  NOT NULL DEFAULT '',
    slug           VARCHAR(64)  NOT NULL DEFAULT '',
    client_id      VARCHAR(255) NOT NULL DEFAULT '',
    client_secret  {LONGTEXT},
    authorize_url  VARCHAR(512) NOT NULL DEFAULT '',
    token_url      VARCHAR(512) NOT NULL DEFAULT '',
    userinfo_url   VARCHAR(512) NOT NULL DEFAULT '',
    scopes         VARCHAR(255) NOT NULL DEFAULT '',
    enabled        {BOOL}       NOT NULL DEFAULT {TRUE},
    created_time   {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_custom_oauth_slug ON custom_oauth_providers (slug);

CREATE TABLE IF NOT EXISTS external_identity_claims (
    id         {PK},
    provider   VARCHAR(32)  NOT NULL DEFAULT '',
    claim_key  VARCHAR(64)  NOT NULL DEFAULT '',
    claim_value VARCHAR(255) NOT NULL DEFAULT ''
);

-- ---------------------------------------------------------------- 认证流程（OAuth state 等）
CREATE TABLE IF NOT EXISTS auth_flows (
    id          {PK},
    flow_id     VARCHAR(64)  NOT NULL DEFAULT '',
    kind        VARCHAR(32)  NOT NULL DEFAULT '',
    payload     {LONGTEXT},
    created_at  {TS}         NOT NULL DEFAULT 0,
    expires_at  {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_auth_flows_id ON auth_flows (flow_id);

CREATE TABLE IF NOT EXISTS login_encryption_keys (
    id          {PK},
    key_id      VARCHAR(64) NOT NULL DEFAULT '',
    public_key  {LONGTEXT},
    created_at  {TS}        NOT NULL DEFAULT 0,
    expires_at  {TS}        NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS authz_roles (
    id          {PK},
    name        VARCHAR(64) NOT NULL DEFAULT '',
    permissions {LONGTEXT},
    created_at  {TS}        NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS casbin_rule (
    id    {PK},
    ptype VARCHAR(16)  NOT NULL DEFAULT '',
    v0    VARCHAR(128) NOT NULL DEFAULT '',
    v1    VARCHAR(128) NOT NULL DEFAULT '',
    v2    VARCHAR(128) NOT NULL DEFAULT '',
    v3    VARCHAR(128) NOT NULL DEFAULT '',
    v4    VARCHAR(128) NOT NULL DEFAULT '',
    v5    VARCHAR(128) NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_casbin_ptype ON casbin_rule (ptype);

-- ---------------------------------------------------------------- 签到 / 余额流水
CREATE TABLE IF NOT EXISTS checkins (
    id          {PK},
    user_id     BIGINT NOT NULL DEFAULT 0,
    checkin_date VARCHAR(16) NOT NULL DEFAULT '',
    quota       BIGINT NOT NULL DEFAULT 0,
    created_at  {TS}   NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_checkin_user_date ON checkins (user_id, checkin_date);

CREATE TABLE IF NOT EXISTS quota_datas (
    id          {PK},
    user_id     BIGINT      NOT NULL DEFAULT 0,
    quota       BIGINT      NOT NULL DEFAULT 0,
    model_name  VARCHAR(128) NOT NULL DEFAULT '',
    created_at  {TS}        NOT NULL DEFAULT 0,
    detail      {LONGTEXT}
);

-- ---------------------------------------------------------------- 订阅
CREATE TABLE IF NOT EXISTS subscription_plans (
    id            {PK},
    title         VARCHAR(128) NOT NULL DEFAULT '',
    price         {REAL}       NOT NULL DEFAULT 0,
    duration_days INT          NOT NULL DEFAULT 30,
    quota         BIGINT       NOT NULL DEFAULT 0,
    group_name    VARCHAR(64)  NOT NULL DEFAULT '',
    enabled       {BOOL}       NOT NULL DEFAULT {TRUE},
    description   {LONGTEXT},
    created_time  {TS}         NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS subscription_orders (
    id          {PK},
    user_id     BIGINT      NOT NULL DEFAULT 0,
    plan_id     BIGINT      NOT NULL DEFAULT 0,
    money       {REAL}      NOT NULL DEFAULT 0,
    trade_no    VARCHAR(128) NOT NULL DEFAULT '',
    status      INT         NOT NULL DEFAULT 1,
    create_time {TS}        NOT NULL DEFAULT 0,
    complete_time {TS}      NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS user_subscriptions (
    id          {PK},
    user_id     BIGINT NOT NULL DEFAULT 0,
    plan_id     BIGINT NOT NULL DEFAULT 0,
    quota       BIGINT NOT NULL DEFAULT 0,
    used_quota  BIGINT NOT NULL DEFAULT 0,
    start_time  {TS}   NOT NULL DEFAULT 0,
    end_time    {TS}   NOT NULL DEFAULT 0,
    status      INT    NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS idx_user_subs_user ON user_subscriptions (user_id);

CREATE TABLE IF NOT EXISTS subscription_pre_consume_records (
    id             {PK},
    user_id        BIGINT NOT NULL DEFAULT 0,
    subscription_id BIGINT NOT NULL DEFAULT 0,
    quota          BIGINT NOT NULL DEFAULT 0,
    created_at     {TS}   NOT NULL DEFAULT 0
);

-- ---------------------------------------------------------------- 任务（异步生成类）
CREATE TABLE IF NOT EXISTS tasks (
    id          {PK},
    task_id     VARCHAR(64)  NOT NULL DEFAULT '',
    user_id     BIGINT       NOT NULL DEFAULT 0,
    platform    VARCHAR(32)  NOT NULL DEFAULT '',
    status      VARCHAR(32)  NOT NULL DEFAULT '',
    model       VARCHAR(128) NOT NULL DEFAULT '',
    action      VARCHAR(64)  NOT NULL DEFAULT '',
    submit_time {TS}         NOT NULL DEFAULT 0,
    finish_time {TS}         NOT NULL DEFAULT 0,
    progress    VARCHAR(32)  NOT NULL DEFAULT '',
    quota       BIGINT       NOT NULL DEFAULT 0,
    data        {LONGTEXT},
    fail_reason {LONGTEXT},
    channel_id  BIGINT       NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_tasks_task_id ON tasks (task_id);
CREATE INDEX IF NOT EXISTS idx_tasks_user ON tasks (user_id);

CREATE TABLE IF NOT EXISTS midjourneys (
    id          {PK},
    code        INT          NOT NULL DEFAULT 0,
    user_id     BIGINT       NOT NULL DEFAULT 0,
    action      VARCHAR(64)  NOT NULL DEFAULT '',
    mj_id       VARCHAR(64)  NOT NULL DEFAULT '',
    prompt      {LONGTEXT},
    status      VARCHAR(32)  NOT NULL DEFAULT '',
    progress    VARCHAR(32)  NOT NULL DEFAULT '',
    submit_time {TS}         NOT NULL DEFAULT 0,
    start_time  {TS}         NOT NULL DEFAULT 0,
    finish_time {TS}         NOT NULL DEFAULT 0,
    image_url   {LONGTEXT},
    quota       BIGINT       NOT NULL DEFAULT 0
);

-- ---------------------------------------------------------------- 插件
CREATE TABLE IF NOT EXISTS task_plugins (
    id          {PK},
    name        VARCHAR(128) NOT NULL DEFAULT '',
    plugin_id   VARCHAR(128) NOT NULL DEFAULT '',
    version     VARCHAR(32)  NOT NULL DEFAULT '',
    enabled     {BOOL}       NOT NULL DEFAULT {TRUE},
    config      {LONGTEXT},
    created_time {TS}        NOT NULL DEFAULT 0,
    updated_time {TS}        NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_task_plugins_id ON task_plugins (plugin_id);

-- ---------------------------------------------------------------- 系统任务
CREATE TABLE IF NOT EXISTS system_tasks (
    id           {PK},
    task_id      VARCHAR(64)  NOT NULL DEFAULT '',
    task_type    VARCHAR(64)  NOT NULL DEFAULT '',
    status       VARCHAR(32)  NOT NULL DEFAULT '',
    payload      {LONGTEXT},
    result       {LONGTEXT},
    created_at   {TS}         NOT NULL DEFAULT 0,
    updated_at   {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_system_tasks_id ON system_tasks (task_id);

CREATE TABLE IF NOT EXISTS system_task_locks (
    lock_key   VARCHAR(128) NOT NULL,
    owner      VARCHAR(128) NOT NULL DEFAULT '',
    expires_at {TS}         NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_task_locks_key ON system_task_locks (lock_key);

CREATE TABLE IF NOT EXISTS system_instances (
    id          {PK},
    instance_id VARCHAR(64)  NOT NULL DEFAULT '',
    hostname    VARCHAR(128) NOT NULL DEFAULT '',
    version     VARCHAR(32)  NOT NULL DEFAULT '',
    started_at  {TS}         NOT NULL DEFAULT 0,
    last_seen   {TS}         NOT NULL DEFAULT 0,
    meta        {LONGTEXT}
);

-- ---------------------------------------------------------------- 性能指标
CREATE TABLE IF NOT EXISTS perf_metrics (
    id          {PK},
    metric_name VARCHAR(128) NOT NULL DEFAULT '',
    metric_value {REAL}      NOT NULL DEFAULT 0,
    labels      {LONGTEXT},
    created_at  {TS}         NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_perf_name_time ON perf_metrics (metric_name, created_at);

-- ---------------------------------------------------------------- 初始化标记
CREATE TABLE IF NOT EXISTS setups (
    id         {PK},
    setup_key  VARCHAR(64) NOT NULL DEFAULT '',
    setup_value {LONGTEXT},
    created_at {TS}        NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS uk_setups_key ON setups (setup_key);

-- ---------------------------------------------------------------- 预填分组
CREATE TABLE IF NOT EXISTS prefill_groups (
    id         {PK},
    group_name VARCHAR(64) NOT NULL DEFAULT '',
    content    {LONGTEXT},
    sort       INT        NOT NULL DEFAULT 0
);
