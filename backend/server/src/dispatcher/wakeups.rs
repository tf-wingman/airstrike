//! Coalesce hints from API handlers. Durable work always comes from storage.

use std::{collections::BTreeMap, sync::Mutex};
use tokio::sync::watch;
use tokio_util::task::TaskTracker;
use uuid::Uuid;

pub(super) struct Wakeups<T> {
    targets: Mutex<BTreeMap<Uuid, watch::Sender<T>>>,
    tasks: TaskTracker,
}

impl<T: Send + Sync + 'static> Wakeups<T> {
    pub fn new() -> Self {
        Self {
            targets: Mutex::new(BTreeMap::new()),
            tasks: TaskTracker::new(),
        }
    }

    /// One local supervisor per Target. A notification concurrent with its
    /// last database read remains pending until it checks for work again.
    pub fn signal<F>(&self, target: Uuid, value: T, serve: impl FnOnce(watch::Receiver<T>) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut targets = self.targets.lock().expect("scheduler registry");
        if self.tasks.is_closed() {
            return;
        }
        let value = if let Some(tx) = targets.get(&target) {
            match tx.send(value) {
                Ok(()) => return,
                Err(error) => error.0,
            }
        } else {
            value
        };
        let (tx, rx) = watch::channel(value);
        targets.insert(target, tx);
        self.tasks.spawn(serve(rx));
    }

    /// Close all channels under the same lock that admits supervisors. Existing
    /// supervisors must drain their current operations before returning.
    pub async fn shutdown(&self) {
        {
            let mut targets = self.targets.lock().expect("scheduler registry");
            self.tasks.close();
            targets.clear();
        }
        self.tasks.wait().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn bursts_share_one_task_per_target_and_shutdown_drains_them() {
        let wakeups = Wakeups::new();
        let launched = AtomicUsize::new(0);
        let drained = Arc::new(AtomicUsize::new(0));
        let serve = |rx: watch::Receiver<usize>| {
            launched.fetch_add(1, Ordering::Relaxed);
            let drained = drained.clone();
            async move {
                assert!(rx.has_changed().is_err());
                drained.fetch_add(*rx.borrow(), Ordering::Relaxed);
            }
        };
        let first = Uuid::now_v7();
        wakeups.signal(first, 10, serve);
        wakeups.signal(first, 20, serve);
        wakeups.signal(Uuid::now_v7(), 30, serve);
        wakeups.shutdown().await;
        wakeups.signal(first, 40, serve);
        assert_eq!(launched.load(Ordering::Relaxed), 2);
        assert_eq!(drained.load(Ordering::Relaxed), 50);
    }
}
