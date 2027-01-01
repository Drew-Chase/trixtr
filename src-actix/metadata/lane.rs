//! Keeps requests to one service within its limits. Going over them gets an
//! address blocked, so every request takes a turn here first.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

use crate::http_error::{Error, Result};

pub struct Limits {
    /// Least time between two requests.
    pub gap: Duration,
    /// Most requests within `window`, for each kind of request.
    pub most: usize,
    pub window: Duration,
    /// Of those, kept for people: background work stops this much earlier.
    pub kept: usize,
}

#[derive(Default)]
struct State {
    last: Option<Instant>,
    recent: HashMap<&'static str, VecDeque<Instant>>,
    blocked_until: Option<Instant>,
}

pub struct Lane {
    name: &'static str,
    limits: Limits,
    state: Mutex<State>,
}

/// Who a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum For {
    /// Someone is waiting for the answer.
    Person,
    Background,
}

impl Lane {
    pub fn new(name: &'static str, limits: Limits) -> Self {
        Self {
            name,
            limits,
            state: Mutex::default(),
        }
    }

    /// Wait for a turn. Fails at once when the limit is used up.
    pub async fn turn(&self, kind: &'static str, who: For) -> Result<()> {
        let mut s = self.state.lock().await;
        let now = Instant::now();
        let busy = |until: Instant| {
            let minutes = until.saturating_duration_since(now).as_secs() / 60 + 1;
            Error::TooManyRequests(format!(
                "{} has had as many questions as it allows; more in {minutes} min",
                self.name
            ))
        };
        if let Some(until) = s.blocked_until.filter(|u| *u > now) {
            return Err(busy(until));
        }
        let recent = s.recent.entry(kind).or_default();
        while recent
            .front()
            .is_some_and(|t| now.duration_since(*t) >= self.limits.window)
        {
            recent.pop_front();
        }
        let most = match who {
            For::Person => self.limits.most,
            For::Background => self.limits.most - self.limits.kept,
        };
        if recent.len() >= most
            && let Some(first) = recent.front()
        {
            return Err(busy(*first + self.limits.window));
        }
        // Holding the lock while waiting puts everyone in a line
        if let Some(last) = s.last {
            let since = last.elapsed();
            if since < self.limits.gap {
                tokio::time::sleep(self.limits.gap - since).await;
            }
        }
        let now = Instant::now();
        s.last = Some(now);
        s.recent.entry(kind).or_default().push_back(now);
        Ok(())
    }

    /// The service said no more for now.
    pub async fn block(&self, time: Duration) {
        self.state.lock().await.blocked_until = Some(Instant::now() + time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stops_at_the_limit_and_keeps_some_for_people() {
        let lane = Lane::new(
            "Test",
            Limits {
                gap: Duration::ZERO,
                most: 3,
                window: Duration::from_secs(60),
                kept: 1,
            },
        );
        for _ in 0..2 {
            lane.turn("a", For::Background).await.unwrap();
        }
        assert!(lane.turn("a", For::Background).await.is_err());
        lane.turn("a", For::Person).await.unwrap();
        assert!(lane.turn("a", For::Person).await.is_err());
        lane.turn("b", For::Background).await.unwrap();
        lane.block(Duration::from_secs(5)).await;
        assert!(lane.turn("b", For::Person).await.is_err());
    }
}
