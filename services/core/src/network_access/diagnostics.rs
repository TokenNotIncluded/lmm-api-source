//! Only fixed route labels and Core reason codes enter the log and rate limiter.
use axum::http::StatusCode;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Denials {
    windows: HashMap<(&'static str, &'static str), (Instant, u64)>,
}

impl Denials {
    pub(super) fn observe(
        &mut self,
        path: &str,
        code: &'static str,
        now: Instant,
    ) -> Option<(&'static str, u64)> {
        let route = match path {
            "/v1/responses" => "responses",
            "/v1/responses/compact" => "responses_compact",
            "/v1/chat/completions" => "chat",
            "/v1/messages" => "messages",
            "/v1/models" => "models",
            "/v1/pricing" => "pricing",
            "/v1/sub2api/billing" => "billing",
            _ => return None,
        };
        let key = (route, code);
        if let Some((last, suppressed)) = self.windows.get_mut(&key) {
            if now.duration_since(*last) < Duration::from_secs(60) {
                *suppressed = suppressed.saturating_add(1);
                return None;
            }
            *last = now;
            return Some((route, std::mem::take(suppressed)));
        }
        self.windows.insert(key, (now, 0));
        Some((route, 0))
    }
}

pub(super) fn report(path: &str, status: StatusCode, code: &'static str) {
    static DENIALS: LazyLock<Mutex<Denials>> = LazyLock::new(Mutex::default);
    let event = DENIALS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .observe(path, code, Instant::now());
    if let Some((route, suppressed)) = event {
        eprintln!(
            "core_access_denied route={route} status={} code={code} suppressed={suppressed}",
            status.as_u16()
        );
    }
}
