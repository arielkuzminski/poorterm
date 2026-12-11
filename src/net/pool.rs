//! Pula wątków z priorytetem: widoczne zadania (Visible) przed tłem (Background), FIFO w obrębie priorytetu.
//!
//! Kolejka tła ma limit długości (najstarsze zadania `Background` są odrzucane, `Visible` nigdy),
//! a zadania zgłoszone przez `submit_with_generation` są pomijane, gdy ich generacja wygasła.
//! Zadanie zgłoszone z `on_drop` dostaje powiadomienie, gdy zostanie wyrzucone z kolejki lub pominięte
//! (bez uruchomienia), żeby zgłaszający mógł zwolnić zasób zarezerwowany pod to zadanie.

use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering as AtomicOrdering},
    },
    thread,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Priority {
    Visible = 0,
    Background = 1,
}

/// Domyślny limit liczby oczekujących zadań `Background`.
pub const DEFAULT_MAX_BACKGROUND: usize = 256;

type Job = Box<dyn FnOnce() + Send>;

struct Queued {
    run: Job,
    /// Generacja zgłoszenia i jej źródło; zadanie z wygasłą generacją jest pomijane przy odbiorze.
    generation: Option<(Arc<AtomicU64>, u64)>,
    /// Wołane (poza blokadą kolejki), gdy zadanie zostaje odrzucone bez uruchomienia.
    on_drop: Option<Job>,
}

#[derive(Default)]
struct Queues {
    visible: VecDeque<Queued>,
    background: VecDeque<Queued>,
}

type Shared = Arc<(Mutex<Queues>, Condvar)>;

pub struct Pool {
    shared: Shared,
    max_background: usize,
    workers: usize,
}

fn lock(m: &Mutex<Queues>) -> MutexGuard<'_, Queues> {
    // Zadania działają poza blokadą, więc zatrucie nie niesie niespójnego stanu kolejek.
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Pool {
    /// Tworzy pulę; panikuje, gdy nie da się uruchomić żadnego wątku (zamiast cichej, martwej puli).
    /// Użyj `try_new`, jeśli błąd ma być obsłużony.
    pub fn new(workers: usize) -> Self {
        Self::try_new(workers).expect("nie udało się uruchomić wątków puli obrazków")
    }

    pub fn try_new(workers: usize) -> io::Result<Self> {
        Self::with_limit(workers, DEFAULT_MAX_BACKGROUND)
    }

    /// Jak `try_new`, z własnym limitem kolejki `Background` (min. 1). Błędy `thread::spawn` nie są
    /// połykane: pula działa na tylu wątkach, ile się uruchomiło (`workers()`), a gdy żaden — zwraca błąd.
    pub fn with_limit(workers: usize, max_background: usize) -> io::Result<Self> {
        let shared: Shared = Arc::new((Mutex::new(Queues::default()), Condvar::new()));
        let mut started = 0;
        let mut last_err = None;
        for i in 0..workers.max(1) {
            let shared = Arc::clone(&shared);
            match thread::Builder::new().name(format!("poorterm-pool-{i}")).spawn(move || worker(&shared)) {
                Ok(_) => started += 1,
                Err(e) => last_err = Some(e),
            }
        }
        if started == 0 {
            return Err(last_err.unwrap_or_else(|| io::Error::other("brak wątków puli")));
        }
        Ok(Self { shared, max_background: max_background.max(1), workers: started })
    }

    /// Liczba faktycznie uruchomionych wątków roboczych.
    pub fn workers(&self) -> usize {
        self.workers
    }

    pub fn submit(&self, prio: Priority, job: Box<dyn FnOnce() + Send>) {
        self.push(prio, Queued { run: job, generation: None, on_drop: None });
    }

    /// Jak `submit`, ale `on_drop` zostanie wywołane, jeśli zadanie nie wykona się, bo wypadło z kolejki
    /// `Background` (przepełnienie). Wywołanie następuje w wątku zgłaszającego, poza blokadą kolejki.
    pub fn submit_with_drop(&self, prio: Priority, job: Box<dyn FnOnce() + Send>, on_drop: Box<dyn FnOnce() + Send>) {
        self.push(prio, Queued { run: job, generation: None, on_drop: Some(on_drop) });
    }

    /// Jak `submit`, ale zadanie jest pomijane, jeśli do jego odbioru `generation` zostanie zmieniona
    /// (np. `fetch_add` przy zmianie kanału lub przeładowaniu), czyli stało się nieaktualne.
    /// Na przyszłość: klient v1 ma jeden kanał na sesję, więc produkcyjny kod tego jeszcze nie woła.
    /// `on_drop` (opcjonalne) działa też przy pominięciu z powodu wygasłej generacji.
    pub fn submit_with_generation(
        &self,
        prio: Priority,
        generation: &Arc<AtomicU64>,
        job: Box<dyn FnOnce() + Send>,
        on_drop: Option<Box<dyn FnOnce() + Send>>,
    ) {
        let expected = generation.load(AtomicOrdering::Acquire);
        self.push(prio, Queued { run: job, generation: Some((Arc::clone(generation), expected)), on_drop });
    }

    /// Liczba oczekujących zadań `(visible, background)`.
    pub fn queued(&self) -> (usize, usize) {
        let q = lock(&self.shared.0);
        (q.visible.len(), q.background.len())
    }

    fn push(&self, prio: Priority, queued: Queued) {
        let (m, cvar) = &*self.shared;
        let mut dropped = Vec::new();
        {
            let mut q = lock(m);
            match prio {
                Priority::Visible => q.visible.push_back(queued),
                Priority::Background => {
                    // Przy przepełnieniu odrzucamy najstarsze zadanie tła (najmniej aktualne).
                    while q.background.len() >= self.max_background {
                        if let Some(old) = q.background.pop_front() {
                            dropped.push(old);
                        }
                    }
                    q.background.push_back(queued);
                }
            }
        }
        cvar.notify_one();
        // Powiadomienia poza blokadą kolejki.
        for old in dropped {
            notify_dropped(old);
        }
    }
}

fn notify_dropped(queued: Queued) {
    if let Some(on_drop) = queued.on_drop {
        // Zły callback nie może zabić wątku zgłaszającego ani roboczego.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(on_drop));
    }
}

fn worker(shared: &Shared) {
    let (m, cvar) = &**shared;
    loop {
        let job = {
            let mut q = lock(m);
            loop {
                if let Some(next) = q.visible.pop_front().or_else(|| q.background.pop_front()) {
                    break next;
                }
                q = cvar.wait(q).unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        };
        if let Some((source, expected)) = &job.generation
            && source.load(AtomicOrdering::Acquire) != *expected
        {
            notify_dropped(job);
            continue;
        }
        // Panika w zadaniu nie może zabić całej puli.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job.run));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Blokuje jedyny wątek puli i zwraca nadajnik zwalniający bramkę.
    fn block_single_worker(pool: &Pool) -> mpsc::Sender<()> {
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        pool.submit(Priority::Visible, Box::new(move || {
            let _ = started_tx.send(());
            let _ = gate_rx.recv();
        }));
        started_rx.recv().unwrap();
        gate_tx
    }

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

    #[test]
    fn background_queue_drops_oldest_but_never_visible() {
        let pool = Pool::with_limit(1, 2).unwrap();
        let gate = block_single_worker(&pool);
        let (done_tx, done_rx) = mpsc::channel::<String>();
        for i in 0..5 {
            let tx = done_tx.clone();
            pool.submit(Priority::Background, Box::new(move || {
                let _ = tx.send(format!("B{i}"));
            }));
        }
        for i in 0..3 {
            let tx = done_tx.clone();
            pool.submit(Priority::Visible, Box::new(move || {
                let _ = tx.send(format!("V{i}"));
            }));
        }
        assert_eq!(pool.queued(), (3, 2));
        gate.send(()).unwrap();
        drop(done_tx);
        let order: Vec<String> = done_rx.iter().collect();
        assert_eq!(order, vec!["V0", "V1", "V2", "B3", "B4"]);
    }

    #[test]
    fn stale_generation_jobs_are_skipped() {
        let pool = Pool::new(1);
        let gate = block_single_worker(&pool);
        let generation = Arc::new(AtomicU64::new(0));
        let (done_tx, done_rx) = mpsc::channel::<&'static str>();
        for name in ["stare1", "stare2"] {
            let tx = done_tx.clone();
            pool.submit_with_generation(Priority::Visible, &generation, Box::new(move || {
                let _ = tx.send(name);
            }), None);
        }
        generation.fetch_add(1, AtomicOrdering::AcqRel);
        let tx = done_tx.clone();
        pool.submit_with_generation(Priority::Visible, &generation, Box::new(move || {
            let _ = tx.send("nowe");
        }), None);
        gate.send(()).unwrap();
        assert_eq!(done_rx.recv().unwrap(), "nowe");
        assert!(done_rx.recv_timeout(std::time::Duration::from_millis(200)).is_err());
    }

    #[test]
    fn overflowed_background_job_calls_on_drop() {
        let pool = Pool::with_limit(1, 1).unwrap();
        let gate = block_single_worker(&pool);
        let (drop_tx, drop_rx) = mpsc::channel::<&'static str>();
        for name in ["A", "B"] {
            let tx = drop_tx.clone();
            pool.submit_with_drop(Priority::Background, Box::new(|| {}), Box::new(move || {
                let _ = tx.send(name);
            }));
        }
        // Limit 1: "A" wypadło z kolejki, "B" czeka i nie dostaje powiadomienia.
        assert_eq!(drop_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), "A");
        gate.send(()).unwrap();
        assert!(drop_rx.recv_timeout(std::time::Duration::from_millis(200)).is_err());
    }

    #[test]
    fn stale_generation_job_calls_on_drop() {
        let pool = Pool::new(1);
        let gate = block_single_worker(&pool);
        let generation = Arc::new(AtomicU64::new(0));
        let (drop_tx, drop_rx) = mpsc::channel::<()>();
        pool.submit_with_generation(Priority::Visible, &generation, Box::new(|| {}), Some(Box::new(move || {
            let _ = drop_tx.send(());
        })));
        generation.fetch_add(1, AtomicOrdering::AcqRel);
        gate.send(()).unwrap();
        assert!(drop_rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn panicking_job_does_not_kill_worker() {
        let pool = Pool::new(1);
        pool.submit(Priority::Visible, Box::new(|| panic!("test")));
        let (tx, rx) = mpsc::channel();
        pool.submit(Priority::Visible, Box::new(move || {
            let _ = tx.send(());
        }));
        assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn try_new_reports_started_workers() {
        let pool = Pool::try_new(3).unwrap();
        assert_eq!(pool.workers(), 3);
    }
}
