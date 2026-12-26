//! Cooperative cancellation for long-running container jobs.
//!
//! An import can run for minutes over a large file. The frontend cannot kill a
//! command once it is in flight, so instead it flags the job here and the
//! command's own loop notices between documents and stops. Cancellation is
//! therefore always observed at a document boundary: whatever was written stays
//! written, and the result reports how far the job got.

use std::collections::HashSet;
use std::sync::Mutex;

/// Identifies a job by the container it writes to.
///
/// A container only ever hosts one long-running job at a time in the UI, so the
/// target is enough to address it and the frontend does not have to invent and
/// track a job id.
pub fn job_key(connection_id: &str, database: &str, container: &str) -> String {
    format!("{}\u{1f}{}\u{1f}{}", connection_id, database, container)
}

/// Tracks which jobs are running and which have been asked to stop.
#[derive(Debug, Default)]
pub struct CancellationRegistry {
    state: Mutex<RegistryState>,
}

#[derive(Debug, Default)]
struct RegistryState {
    running: HashSet<String>,
    cancelled: HashSet<String>,
}

impl CancellationRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks a job as running, clearing any cancellation left over from a
    /// previous run against the same container.
    pub fn begin(&self, key: &str) {
        let mut state = self.lock();
        state.running.insert(key.to_string());
        state.cancelled.remove(key);
    }

    /// Drops the job's registration, whether it finished or was cancelled.
    pub fn finish(&self, key: &str) {
        let mut state = self.lock();
        state.running.remove(key);
        state.cancelled.remove(key);
    }

    /// Asks a running job to stop. Returns `false` when nothing is running for
    /// that container, so the caller can say so instead of silently no-opping.
    pub fn cancel(&self, key: &str) -> bool {
        let mut state = self.lock();
        if !state.running.contains(key) {
            return false;
        }
        state.cancelled.insert(key.to_string())
    }

    pub fn is_cancelled(&self, key: &str) -> bool {
        self.lock().cancelled.contains(key)
    }

    /// A poisoned lock only means some other thread panicked while holding it;
    /// the set itself is still consistent, so cancellation keeps working.
    fn lock(&self) -> std::sync::MutexGuard<'_, RegistryState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_key_separates_its_components() {
        assert_ne!(job_key("a", "b", "c"), job_key("a", "bc", ""));
    }

    #[test]
    fn cancelling_an_unknown_job_reports_nothing_to_cancel() {
        let registry = CancellationRegistry::new();
        assert!(!registry.cancel("missing"));
        assert!(!registry.is_cancelled("missing"));
    }

    #[test]
    fn a_running_job_can_be_cancelled() {
        let registry = CancellationRegistry::new();
        registry.begin("job");

        assert!(registry.cancel("job"));
        assert!(registry.is_cancelled("job"));
    }

    #[test]
    fn finishing_clears_the_cancellation_flag() {
        let registry = CancellationRegistry::new();
        registry.begin("job");
        registry.cancel("job");

        registry.finish("job");

        assert!(!registry.is_cancelled("job"));
        assert!(!registry.cancel("job"));
    }

    #[test]
    fn a_new_run_starts_uncancelled_even_if_the_previous_one_was_stopped() {
        let registry = CancellationRegistry::new();
        registry.begin("job");
        registry.cancel("job");

        registry.begin("job");

        assert!(!registry.is_cancelled("job"));
    }
}
