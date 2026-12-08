//! Pula wątków z priorytetem: widoczne zadania (Visible) przed tłem (Background), FIFO w obrębie priorytetu.

use std::{
    cmp::Ordering,
    collections::BinaryHeap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering as AtomicOrdering},
    },
    thread,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Priority {
    Visible = 0,
    Background = 1,
}

type Job = Box<dyn FnOnce() + Send>;

struct Queued {
    prio: Priority,
    seq: u64,
    run: Job,
}

impl Queued {
    /// `BinaryHeap` jest maksymalny, więc porządek jest odwrócony: mniejszy priorytet i seq = wyżej.
    fn rank(&self) -> (Priority, u64) {
        (self.prio, self.seq)
    }
}

impl PartialEq for Queued {
    fn eq(&self, other: &Self) -> bool {
        self.rank() == other.rank()
    }
}
impl Eq for Queued {}
impl PartialOrd for Queued {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Queued {
    fn cmp(&self, other: &Self) -> Ordering {
        other.rank().cmp(&self.rank())
    }
}

type Shared = Arc<(Mutex<BinaryHeap<Queued>>, Condvar)>;

pub struct Pool {
    shared: Shared,
    seq: AtomicU64,
}

impl Pool {
    pub fn new(workers: usize) -> Self {
        let shared: Shared = Arc::new((Mutex::new(BinaryHeap::new()), Condvar::new()));
        for _ in 0..workers.max(1) {
            let shared = Arc::clone(&shared);
            thread::spawn(move || worker(&shared));
        }
        Self { shared, seq: AtomicU64::new(0) }
    }

    pub fn submit(&self, prio: Priority, job: Box<dyn FnOnce() + Send>) {
        let seq = self.seq.fetch_add(1, AtomicOrdering::Relaxed);
        let (lock, cvar) = &*self.shared;
        lock.lock().unwrap().push(Queued { prio, seq, run: job });
        cvar.notify_one();
    }
}

fn worker(shared: &Shared) {
    let (lock, cvar) = &**shared;
    loop {
        let job = {
            let mut heap = lock.lock().unwrap();
            loop {
                if let Some(q) = heap.pop() {
                    break q.run;
                }
                heap = cvar.wait(heap).unwrap();
            }
        };
        // Panika w zadaniu nie może zabić całej puli.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn pool_runs_visible_before_background() {
        let pool = Pool::new(1);
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<&'static str>();
        // Blokujemy jedyny wątek, żeby zadania ustawiły się w kolejce.
        pool.submit(Priority::Visible, Box::new(move || {
            let _ = gate_rx.recv();
        }));
        for (prio, name) in [(Priority::Background, "B"), (Priority::Visible, "V1"), (Priority::Visible, "V2")] {
            let tx = done_tx.clone();
            pool.submit(prio, Box::new(move || {
                let _ = tx.send(name);
            }));
        }
        gate_tx.send(()).unwrap();
        let order: Vec<&str> = (0..3).map(|_| done_rx.recv().unwrap()).collect();
        assert_eq!(order, vec!["V1", "V2", "B"]);
    }
}
