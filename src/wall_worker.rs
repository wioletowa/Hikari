//! Один рабочий поток для обоев; входная ячейка хранит только последний запрос.
use std::io;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Condvar, Mutex,
};

struct Inbox<T> {
    pending: Mutex<Option<(u64, T)>>,
    ready: Condvar,
    generation: AtomicU64,
    closing: AtomicBool,
}

impl<T> Inbox<T> {
    fn stop(&self) {
        let abandoned = {
            let mut slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            self.closing.store(true, Ordering::Release);
            slot.take()
        };
        self.ready.notify_one();
        drop(abandoned);
    }
}

pub struct Ticket<'a> {
    id: u64,
    generation: &'a AtomicU64,
    closing: &'a AtomicBool,
}

impl Ticket<'_> {
    pub fn current(&self) -> bool {
        !self.closing.load(Ordering::Acquire) && self.generation.load(Ordering::Acquire) == self.id
    }
}

/// Владение общим состоянием не удерживает App. При выходе декодер
/// завершает текущий вызов библиотеки сам, новых заданий он больше не берёт.
pub struct Worker<T> {
    inbox: Arc<Inbox<T>>,
}

impl<T: Send + 'static> Worker<T> {
    /// false из обработчика означает, что получатель закрылся.
    pub fn spawn(
        mut process: impl FnMut(u64, T, Ticket<'_>) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let inbox = Arc::new(Inbox {
            pending: Mutex::new(None),
            ready: Condvar::new(),
            generation: AtomicU64::new(0),
            closing: AtomicBool::new(false),
        });
        let owner = inbox.clone();
        std::thread::Builder::new()
            .name("hikari-wall".into())
            .spawn(move || {
                loop {
                    let (id, value) = {
                        let slot = owner.pending.lock().unwrap_or_else(|e| e.into_inner());
                        let mut slot = owner
                            .ready
                            .wait_while(slot, |s| {
                                s.is_none() && !owner.closing.load(Ordering::Acquire)
                            })
                            .unwrap_or_else(|e| e.into_inner());
                        if owner.closing.load(Ordering::Acquire) {
                            break;
                        }
                        let Some(work) = slot.take() else {
                            break;
                        };
                        work
                    };
                    let ticket = Ticket {
                        id,
                        generation: &owner.generation,
                        closing: &owner.closing,
                    };
                    if ticket.current() && !process(id, value, ticket) {
                        break;
                    }
                }
                owner.stop();
            })?;
        Ok(Self { inbox })
    }

    pub fn submit(&self, id: u64, value: T) -> bool {
        let displaced = {
            let mut slot = self.inbox.pending.lock().unwrap_or_else(|e| e.into_inner());
            if self.inbox.closing.load(Ordering::Acquire) {
                return false;
            }
            self.inbox.generation.store(id, Ordering::Release);
            slot.replace((id, value))
        };
        self.inbox.ready.notify_one();
        drop(displaced);
        true
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.inbox.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn only_last_pending_job_survives_and_active_ticket_expires() {
        let (entered, observed) = mpsc::channel();
        let (release, blocker) = mpsc::channel();
        let (finished, results) = mpsc::channel();
        let worker = Worker::spawn(move |id, _: u64, ticket| {
            entered.send(id).unwrap();
            if id == 1 {
                blocker.recv_timeout(WAIT).unwrap();
            }
            finished.send((id, ticket.current())).unwrap();
            true
        })
        .unwrap();
        assert!(worker.submit(1, 1));
        assert_eq!(observed.recv_timeout(WAIT).unwrap(), 1);
        for id in 2..=64 {
            assert!(worker.submit(id, id));
        }
        release.send(()).unwrap();
        assert_eq!(results.recv_timeout(WAIT).unwrap(), (1, false));
        assert_eq!(observed.recv_timeout(WAIT).unwrap(), 64);
        assert_eq!(results.recv_timeout(WAIT).unwrap(), (64, true));
        assert!(observed.try_recv().is_err());
    }

    #[test]
    fn closed_consumer_stops_worker_and_rejects_later_requests() {
        let (alive, lifetime) = mpsc::channel::<()>();
        let worker = Worker::spawn(move |_, _: (), _| {
            let _keep_alive = &alive;
            false
        })
        .unwrap();
        assert!(worker.submit(1, ()));
        assert_eq!(
            lifetime.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert!(!worker.submit(2, ()));
    }

    #[test]
    fn shutdown_cancels_running_and_discards_waiting_without_join() {
        let (entered, observed) = mpsc::channel();
        let (release, blocker) = mpsc::channel();
        let (finished, results) = mpsc::channel();
        let worker = Worker::spawn(move |id, _: (), ticket| {
            entered.send(id).unwrap();
            blocker.recv_timeout(WAIT).unwrap();
            finished.send(ticket.current()).unwrap();
            true
        })
        .unwrap();
        assert!(worker.submit(1, ()));
        assert_eq!(observed.recv_timeout(WAIT).unwrap(), 1);
        assert!(worker.submit(2, ()));
        drop(worker);
        release.send(()).unwrap();
        assert!(!results.recv_timeout(WAIT).unwrap());
        assert_eq!(
            observed.recv_timeout(WAIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
