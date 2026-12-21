use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Success,
    Warn,
    Error,
    Dropped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEvent {
    pub timestamp: DateTime<Utc>,
    pub level: LogLevel,
    pub category: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub message: String,
    pub done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload")]
pub enum PipelineEvent {
    Log(LogEvent),
    Progress(ProgressEvent),
}

pub trait EventSink: Send + Sync {
    fn emit(&self, event: PipelineEvent);
}

impl dyn EventSink {
    pub fn log(&self, level: LogLevel, category: &str, message: impl Into<String>) {
        self.emit(PipelineEvent::Log(LogEvent {
            timestamp: Utc::now(),
            level,
            category: category.to_string(),
            message: message.into(),
        }));
    }

    pub fn progress(
        &self,
        phase: &str,
        current: usize,
        total: usize,
        message: impl Into<String>,
        done: bool,
    ) {
        self.emit(PipelineEvent::Progress(ProgressEvent {
            phase: phase.to_string(),
            current,
            total,
            message: message.into(),
            done,
        }));
    }
}

pub type SharedSink = Arc<dyn EventSink>;

pub struct TracingEventSink;

impl EventSink for TracingEventSink {
    fn emit(&self, event: PipelineEvent) {
        match event {
            PipelineEvent::Log(log) => match log.level {
                LogLevel::Info => tracing::info!("[{}] {}", log.category, log.message),
                LogLevel::Success => tracing::info!("[{}][OK] {}", log.category, log.message),
                LogLevel::Warn => tracing::warn!("[{}] {}", log.category, log.message),
                LogLevel::Error => tracing::error!("[{}] {}", log.category, log.message),
                LogLevel::Dropped => tracing::debug!("[{}][DROP] {}", log.category, log.message),
            },
            PipelineEvent::Progress(p) => {
                if p.done || p.total == 0 || p.current == p.total || p.current % 25 == 0 {
                    tracing::info!("[{}] {}/{} - {}", p.phase, p.current, p.total, p.message);
                }
            }
        }
    }
}

pub struct ChannelEventSink {
    tx: mpsc::UnboundedSender<PipelineEvent>,
}

impl ChannelEventSink {
    pub fn new(tx: mpsc::UnboundedSender<PipelineEvent>) -> Self {
        Self { tx }
    }
}

impl EventSink for ChannelEventSink {
    fn emit(&self, event: PipelineEvent) {
        let _ = self.tx.send(event);
    }
}

pub struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn emit(&self, _event: PipelineEvent) {}
}
