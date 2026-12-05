//! Pula wątków pobierania z priorytetem.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Priority {
    Visible = 0,
    Background = 1,
}

type Job = Box<dyn FnOnce() + Send>;

struct Item {
    prio: Priority,
    seq: u64,
    job: Job,
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.prio == other.prio && self.seq == other.seq
    }
}
impl Eq for Item {}
impl PartialOrd for Item {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Item {
    // BinaryHeap to kopiec maksymalny: "największy" = najniższy priorytet liczbowy, potem najstarszy.
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .prio
            .cmp(&self.prio)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

struct State {
    heap: BinaryHeap<Item>,
    next_seq: u64,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

/// Pula wątków z dwoma poziomami priorytetu (FIFO w obrębie poziomu).
pub struct Pool {
    shared: Arc<Shared>,
}

impl Pool {
    pub fn new(workers: usize) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                heap: BinaryHeap::new(),
                next_seq: 0,
                closed: false,
            }),
            cv: Condvar::new(),
        });
        for _ in 0..workers.max(1) {
            let sh = Arc::clone(&shared);
            std::thread::spawn(move || {
                loop {
                    let job = {
                        let mut st = sh.state.lock().unwrap();
                        loop {
                            if let Some(item) = st.heap.pop() {
                                break Some(item.job);
                            }
                            if st.closed {
                                break None;
                            }
                            st = sh.cv.wait(st).unwrap();
                        }
                    };
                    match job {
                        Some(j) => j(),
                        None => return,
                    }
                }
            });
        }
        Self { shared }
    }

    pub fn submit(&self, prio: Priority, job: Box<dyn FnOnce() + Send>) {
        let mut st = self.shared.state.lock().unwrap();
        let seq = st.next_seq;
        st.next_seq += 1;
        st.heap.push(Item { prio, seq, job });
        self.shared.cv.notify_one();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().closed = true;
        self.shared.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn pool_runs_visible_before_background() {
        let pool = Pool::new(1);
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (out_tx, out_rx) = mpsc::channel::<&'static str>();
        // blokuje jedyny wątek, dopóki nie zgłosimy pozostałych zadań
        pool.submit(
            Priority::Visible,
            Box::new(move || {
                started_tx.send(()).unwrap();
                gate_rx.recv().unwrap();
            }),
        );
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for (name, prio) in [
            ("B", Priority::Background),
            ("V1", Priority::Visible),
            ("V2", Priority::Visible),
        ] {
            let tx = out_tx.clone();
            pool.submit(prio, Box::new(move || tx.send(name).unwrap()));
        }
        gate_tx.send(()).unwrap();
        let got: Vec<_> = (0..3)
            .map(|_| out_rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(got, ["V1", "V2", "B"]);
    }

    #[test]
    fn pool_is_fifo_within_priority() {
        let pool = Pool::new(1);
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (out_tx, out_rx) = mpsc::channel::<usize>();
        pool.submit(
            Priority::Background,
            Box::new(move || {
                started_tx.send(()).unwrap();
                gate_rx.recv().unwrap();
            }),
        );
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        for i in 0..20 {
            let tx = out_tx.clone();
            pool.submit(Priority::Background, Box::new(move || tx.send(i).unwrap()));
        }
        gate_tx.send(()).unwrap();
        let got: Vec<_> = (0..20)
            .map(|_| out_rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(got, (0..20).collect::<Vec<_>>());
    }
}
