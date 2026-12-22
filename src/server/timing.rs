//! Optional diagnostics. Only operation class and duration, capped for the process.
use super::Request;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    OnceLock,
};
use std::time::Instant;

const SAMPLES: usize = 128;
static ENABLED: OnceLock<bool> = OnceLock::new();
static REMAINING: AtomicUsize = AtomicUsize::new(SAMPLES);

fn take_sample(budget: &AtomicUsize) -> bool {
    budget
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
}

pub(super) struct Timer(&'static str, Instant);

impl Timer {
    pub(super) fn begin(request: &Request) -> Option<Self> {
        if !*ENABLED.get_or_init(|| std::env::var("TFM2_EDITOR_TIMING").as_deref() == Ok("1"))
            || !take_sample(&REMAINING)
        {
            return None;
        }
        let class = match request {
            Request::Apply { .. } | Request::ConfirmReview { .. } => "apply",
            Request::Undo | Request::RosterUndo { .. } => "undo",
            Request::Roster { .. } => "roster",
            Request::List { .. } | Request::Browse { .. } => "browse",
            Request::Detail { .. } => "detail",
            Request::GetSigningPolicy | Request::SetSigningPolicy(_) => "settings",
            _ => "review",
        };
        Some(Self(class, Instant::now()))
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        eprintln!(
            "[Game Editor] {} {} us",
            self.0,
            self.1.elapsed().as_micros()
        );
    }
}

#[test]
fn exhausted_budget_stays_at_zero() {
    let budget = AtomicUsize::new(SAMPLES);
    for _ in 0..SAMPLES {
        assert!(take_sample(&budget));
    }
    assert!(!take_sample(&budget));
    assert!(!take_sample(&budget));
    assert_eq!(budget.load(Ordering::Relaxed), 0);
}
