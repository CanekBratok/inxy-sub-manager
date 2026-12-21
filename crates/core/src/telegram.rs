use crate::events::{LogLevel, SharedSink};
use crate::models::{RunStats, TelegramConfig};
use anyhow::{anyhow, Result};
use chrono::Utc;
use reqwest::Client;
use serde_json::json;
use std::time::Duration;

pub async fn maybe_send_low_nodes_alert(
    cfg: &TelegramConfig,
    stats: &RunStats,
    sink: &SharedSink,
) -> bool {
    if cfg.bot_token.trim().is_empty() || cfg.chat_id.trim().is_empty() {
        return false;
    }

    if stats.active_alive >= cfg.alert_threshold {
        return false;
    }

    let text = format!(
        "⚠️ <b>INXY Whitelist Sub — мало живых узлов!</b>\n\n\
        • Живых узлов: <b>{}</b> (порог: {})\n\
        • В карантине: {}\n\
        • Источников обработано: {}/{}\n\
        • После фильтра whitelist: {}\n\
        • Этап 1 (TCP/TLS): {}\n\
        • Этап 2 (реальный трафик): {}\n\
        • Время (UTC): <code>{}</code>",
        stats.active_alive,
        cfg.alert_threshold,
        stats.quarantined_count,
        stats.sources_ok,
        stats.sources_total,
        stats.after_whitelist,
        stats.stage1_passed,
        if stats.real_check_used {
            stats.stage2_passed.to_string()
        } else {
            "выкл.".to_string()
        },
        Utc::now().format("%Y-%m-%d %H:%M:%S")
    );

    match send_telegram_message(&cfg.bot_token, &cfg.chat_id, &text).await {
        Ok(()) => {
            sink.log(
                LogLevel::Warn,
                "telegram",
                format!(
                    "Отправлен алерт в Telegram (живых узлов: {} < {})",
                    stats.active_alive, cfg.alert_threshold
                ),
            );
            true
        }
        Err(e) => {
            sink.log(
                LogLevel::Error,
                "telegram",
                format!("Ошибка отправки Telegram-алерта: {}", e),
            );
            false
        }
    }
}

pub async fn send_test_alert(cfg: &TelegramConfig) -> Result<()> {
    if cfg.bot_token.trim().is_empty() || cfg.chat_id.trim().is_empty() {
        return Err(anyhow!("Заполните TG_BOT_TOKEN и TG_CHAT_ID"));
    }
    let text = format!(
        "✅ <b>INXY Sub Manager</b>\nТестовое уведомление успешно доставлено ({} UTC).",
        Utc::now().format("%Y-%m-%d %H:%M:%S")
    );
    send_telegram_message(&cfg.bot_token, &cfg.chat_id, &text).await
}

async fn send_telegram_message(bot_token: &str, chat_id: &str, html_text: &str) -> Result<()> {
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;

    let url = format!("https://api.telegram.org/bot{}/sendMessage", bot_token.trim());
    let resp = client
        .post(&url)
        .json(&json!({
            "chat_id": chat_id.trim(),
            "text": html_text,
            "parse_mode": "HTML",
            "disable_web_page_preview": true
        }))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Telegram API вернул {}: {}", status, body));
    }

    Ok(())
}
