//! SMTP 邮件发送。
//!
//! 配置存在 `options` 表里（键名与原项目 `new-api` 一致），因此两边的配置可以直接互通：
//! `SMTPServer` / `SMTPPort` / `SMTPAccount` / `SMTPToken` / `SMTPFrom` / `SMTPSSLEnabled`。
//!
//! 设计取向：
//! - **每次发送都重新读配置并建连接**。发信是低频操作（注册验证码、密码重置），
//!   不值得维护长连接池；也让「改配置立即生效」成为自然结果。
//! - **失败信息原样上报**给管理端（测试发信时最有价值的就是上游的真实报错），
//!   但不记录密码。

use lettre::message::{header::ContentType, Mailbox};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use nac_core::error::{AppError, ErrorCode, Result};
use nac_storage::Store;

/// 从 `options` 读出的 SMTP 配置。
#[derive(Debug, Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub account: String,
    pub password: String,
    pub from: String,
    /// true 表示直接 TLS（465），false 走 STARTTLS（587）。
    pub implicit_tls: bool,
}

impl SmtpConfig {
    pub async fn load(store: &Store) -> Result<Self> {
        let host = store.get_option("SMTPServer").await?.unwrap_or_default();
        let port = store.get_option_i64("SMTPPort", 587).await.clamp(1, 65535) as u16;
        let account = store.get_option("SMTPAccount").await?.unwrap_or_default();
        let password = store.get_option("SMTPToken").await?.unwrap_or_default();
        let from = store
            .get_option("SMTPFrom")
            .await?
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| account.clone());
        let implicit_tls = store.get_option_bool("SMTPSSLEnabled", false).await;
        Ok(Self { host: host.trim().to_string(), port, account, password, from, implicit_tls })
    }

    pub fn is_configured(&self) -> bool {
        !self.host.is_empty() && !self.account.is_empty()
    }

    fn transport(&self) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
        let builder = if self.implicit_tls {
            AsyncSmtpTransport::<Tokio1Executor>::relay(&self.host)
                .map_err(|e| AppError::internal(format!("SMTP 配置无效: {e}")))?
                .port(self.port)
        } else {
            // `starttls_relay` 会先明文连接再升级，适合 587
            AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&self.host)
                .map_err(|e| AppError::internal(format!("SMTP 配置无效: {e}")))?
                .port(self.port)
        };
        Ok(builder
            .credentials(Credentials::new(self.account.clone(), self.password.clone()))
            .build())
    }
}

/// 发一封 HTML 邮件。
pub async fn send_html(cfg: &SmtpConfig, to: &str, subject: &str, html: &str) -> Result<()> {
    if !cfg.is_configured() {
        return Err(AppError::new(
            ErrorCode::InvalidRequest,
            "未配置 SMTP，请先在系统设置中填写邮件服务器",
        ));
    }
    let from: Mailbox = cfg
        .from
        .parse()
        .map_err(|e| AppError::validation(format!("发件人地址无效: {e}")))?;
    let to: Mailbox = to
        .trim()
        .parse()
        .map_err(|e| AppError::validation(format!("收件人地址无效: {e}")))?;

    let msg = Message::builder()
        .from(from)
        .to(to)
        .subject(subject)
        .header(ContentType::TEXT_HTML)
        .body(html.to_string())
        .map_err(|e| AppError::validation(format!("构造邮件失败: {e}")))?;

    cfg.transport()?
        .send(msg)
        .await
        .map_err(|e| AppError::internal(format!("发信失败: {e}")))?;
    Ok(())
}

/// 验证码邮件的正文。文案集中在这里，改模板不用翻 handler。
pub fn verification_mail(code: &str, ttl_minutes: i64) -> String {
    format!(
        r#"<div style="font-family:system-ui,-apple-system,Segoe UI,sans-serif;max-width:480px">
  <h2 style="margin:0 0 12px">邮箱验证码</h2>
  <p style="color:#444">你的验证码是：</p>
  <p style="font-size:28px;font-weight:700;letter-spacing:6px;margin:12px 0">{code}</p>
  <p style="color:#888;font-size:13px">{ttl_minutes} 分钟内有效。若非本人操作，请忽略本邮件。</p>
</div>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfigured_is_detected() {
        let c = SmtpConfig {
            host: String::new(),
            port: 587,
            account: String::new(),
            password: String::new(),
            from: String::new(),
            implicit_tls: false,
        };
        assert!(!c.is_configured());
    }

    #[test]
    fn mail_body_contains_code() {
        let body = verification_mail("123456", 10);
        assert!(body.contains("123456"));
        assert!(body.contains("10 分钟"));
    }

    #[tokio::test]
    async fn send_without_config_fails_fast() {
        let c = SmtpConfig {
            host: String::new(),
            port: 587,
            account: String::new(),
            password: String::new(),
            from: String::new(),
            implicit_tls: false,
        };
        let e = send_html(&c, "a@b.com", "s", "<p>x</p>").await.unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidRequest);
    }

    #[tokio::test]
    async fn invalid_recipient_is_rejected_before_connect() {
        let c = SmtpConfig {
            host: "smtp.example.com".into(),
            port: 587,
            account: "noreply@example.com".into(),
            password: "x".into(),
            from: "noreply@example.com".into(),
            implicit_tls: false,
        };
        // 收件人非法时应在建连之前就报错，避免白等一次网络超时
        assert!(send_html(&c, "not-an-email", "s", "<p>x</p>").await.is_err());
    }
}
