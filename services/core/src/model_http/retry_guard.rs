//! A short, local backoff for repeated complete 503 errors on one exact dispatch.
//! This does not infer non-acceptance, replay requests or change reservation state.
use crate::routing::{CredentialRef, ReleaseVersion, RoutePlan};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(10);
const SLOTS: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    // Already bound to principal, credential, affinity, group, protocol and body.
    fingerprint: [u8; 32],
    version: ReleaseVersion,
    route: u64,
    target: u64,
    credential: CredentialRef,
}

impl Key {
    pub(super) fn single(plans: &[RoutePlan], fingerprint: [u8; 32]) -> Option<Self> {
        let [plan] = plans else { return None };
        let (route, target, credential) = plan.only_candidate_identity()?;
        Some(Self {
            fingerprint,
            version: plan.version(),
            route,
            target,
            credential,
        })
    }
}

struct Entry {
    key: Key,
    until: Instant,
    cooling: bool,
}

// Direct-mapped slots keep memory bounded during a supplier outage. A collision
// can evict a hint, but can never make a different request inherit a cooldown.
pub(super) struct Guard(Box<[Mutex<Option<Entry>>]>);
impl Default for Guard {
    fn default() -> Self {
        Self((0..SLOTS).map(|_| Mutex::new(None)).collect())
    }
}
impl Guard {
    fn slot(&self, key: Key) -> &Mutex<Option<Entry>> {
        let [a, b, ..] = key.fingerprint;
        &self.0[usize::from(u16::from_be_bytes([a, b])) % SLOTS]
    }

    pub(super) fn remaining(&self, key: Key, now: Instant) -> Option<u64> {
        let slot = self.slot(key).lock().ok()?;
        let entry = slot.as_ref()?;
        if entry.key != key || !entry.cooling || now >= entry.until {
            return None;
        }
        Some((entry.until - now).as_secs_f64().ceil() as u64)
    }

    pub(super) fn observe(&self, key: Key, now: Instant, unavailable: bool) {
        let Ok(mut slot) = self.slot(key).lock() else {
            return;
        };
        let previous = slot.as_ref().filter(|e| e.key == key);
        if !unavailable {
            if previous.is_some() {
                *slot = None;
            }
            return;
        }
        let recent = previous.filter(|e| now < e.until);
        if recent.is_some_and(|e| e.cooling) {
            return;
        }
        *slot = Some(Entry {
            key,
            until: now + WINDOW,
            cooling: recent.is_some(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cooldown_is_bounded_exact_and_resets() {
        let guard = Guard::default();
        let key = Key {
            fingerprint: [7; 32],
            version: ReleaseVersion {
                routing: 1,
                pricing: 2,
            },
            route: 1,
            target: 2,
            credential: CredentialRef { id: 7, revision: 1 },
        };
        let now = Instant::now();
        let one = Duration::from_secs(1);
        guard.observe(key, now, true);
        assert_eq!(guard.remaining(key, now), None);
        guard.observe(key, now + one, false);
        guard.observe(key, now + 2 * one, true);
        assert_eq!(guard.remaining(key, now + 2 * one), None);
        guard.observe(key, now + 3 * one, true);
        assert_eq!(guard.remaining(key, now + 3 * one), Some(10));
        let mut different = key;
        different.fingerprint[31] ^= 1;
        for other in [
            different,
            Key { target: 3, ..key },
            Key {
                version: ReleaseVersion {
                    routing: 2,
                    pricing: 2,
                },
                ..key
            },
            Key {
                credential: CredentialRef { id: 7, revision: 2 },
                ..key
            },
        ] {
            assert_eq!(guard.remaining(other, now + 3 * one), None);
            guard.observe(other, now + 3 * one, false);
        }
        guard.observe(key, now + 4 * one, true);
        assert_eq!(
            guard.remaining(key, now + 13 * one - Duration::from_millis(1)),
            Some(1)
        );
        assert_eq!(guard.remaining(key, now + 13 * one), None);
        guard.observe(key, now + 13 * one, true);
        guard.observe(key, now + 23 * one, true);
        assert_eq!(guard.remaining(key, now + 23 * one), None);
    }
}
