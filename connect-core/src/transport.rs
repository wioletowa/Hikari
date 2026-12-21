//! Граница локального транспорта. До готовности проверенного TLS-соединения
//! реальный запуск запрещён; открывать сеть для имитации обнаружения нельзя.

/// Ошибка, которую следует показывать вместо статуса «Идёт поиск».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    AuthenticatedLanUnavailable,
}

/// Запрос относится только к настоящему бэкенду. Не открывает сокеты,
/// не создаёт ключей и не меняет состояние сопряжения.
pub fn request_start() -> Result<(), StartError> {
    Err(StartError::AuthenticatedLanUnavailable)
}

// Одноразовый владелец рабочего потока и ограниченного канала событий.
// В продакшене конструктор не вызывается, пока нет проверенного транспорта.
#[allow(dead_code)]
pub(crate) mod worker {
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    const CAPACITY: usize = 16;
    const POLL_INTERVAL: Duration = Duration::from_millis(25);

    /// Один неблокирующий шаг. Работа, которая ждёт ввода или коммитит
    /// сопряжение, здесь недопустима. Завершение закрывает принадлежащие
    /// реализации ресурсы через Drop.
    pub(crate) enum Poll<Event> {
        Event(Event),
        Idle,
        Finished,
    }

    pub(crate) struct Worker<Event> {
        cancelled: Arc<AtomicBool>,
        events: mpsc::Receiver<Event>,
        thread: Option<JoinHandle<()>>,
    }

    impl<Event: Send + 'static> Worker<Event> {
        pub(crate) fn start<Source>(mut poll: Source) -> io::Result<Self>
        where
            Source: FnMut() -> Poll<Event> + Send + 'static,
        {
            let (send, events) = mpsc::sync_channel(CAPACITY);
            let cancelled = Arc::new(AtomicBool::new(false));
            let stop = Arc::clone(&cancelled);
            let thread = thread::Builder::new()
                .name("hikari-connect-transport".into())
                .spawn(move || {
                    let mut pending = None;
                    while !stop.load(Ordering::Acquire) {
                        let event = match pending.take() {
                            Some(event) => event,
                            None => match poll() {
                                Poll::Event(event) => event,
                                Poll::Idle => {
                                    thread::park_timeout(POLL_INTERVAL);
                                    continue;
                                }
                                Poll::Finished => break,
                            },
                        };
                        match send.try_send(event) {
                            Ok(()) => (),
                            Err(mpsc::TrySendError::Full(event)) => {
                                // Не теряем события и не блокируем завершение,
                                // даже если интерфейс перестал их читать.
                                pending = Some(event);
                                thread::park_timeout(POLL_INTERVAL);
                            }
                            Err(mpsc::TrySendError::Disconnected(_)) => break,
                        }
                    }
                })?;
            Ok(Self {
                cancelled,
                events,
                thread: Some(thread),
            })
        }

        pub(crate) fn try_recv(&self) -> Result<Event, mpsc::TryRecvError> {
            if self.cancelled.load(Ordering::Acquire) {
                return Err(mpsc::TryRecvError::Disconnected);
            }
            let event = self.events.try_recv();
            if event.is_ok() {
                if let Some(thread) = &self.thread {
                    thread.thread().unpark();
                }
            }
            event
        }

        pub(crate) fn stop(&mut self) {
            self.cancelled.store(true, Ordering::Release);
            if let Some(thread) = self.thread.take() {
                thread.thread().unpark();
                let _ = thread.join();
            }
        }
    }

    impl<Event> Drop for Worker<Event> {
        fn drop(&mut self) {
            self.cancelled.store(true, Ordering::Release);
            if let Some(thread) = self.thread.take() {
                thread.thread().unpark();
                // Реализация источника обязана иметь неблокирующий poll.
                let _ = thread.join();
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::AtomicUsize;

        #[test]
        fn private_source_events_stay_ordered_under_backpressure() {
            let mut next = 0;
            let source = move || {
                if next == CAPACITY * 3 {
                    return Poll::Finished;
                }
                let event = next;
                next += 1;
                Poll::Event(event)
            };
            let mut worker = Worker::start(source).unwrap();
            for expected in 0..CAPACITY * 3 {
                let event = worker.events.recv_timeout(Duration::from_secs(2)).unwrap();
                assert_eq!(event, expected);
            }
            worker.stop();
            assert!(matches!(
                worker.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ));
        }

        #[test]
        fn stopping_full_worker_discards_stale_events_and_releases_source() {
            struct Resource(mpsc::Sender<()>);
            impl Drop for Resource {
                fn drop(&mut self) {
                    let _ = self.0.send(());
                }
            }
            let (tx, rx) = mpsc::channel();
            let resource = Resource(tx);
            let count = Arc::new(AtomicUsize::new(0));
            let poll_count = Arc::clone(&count);
            let (full_tx, full_rx) = mpsc::channel();
            let mut worker = Worker::start(move || {
                let _keep = &resource;
                let n = poll_count.fetch_add(1, Ordering::AcqRel);
                if n == CAPACITY {
                    let _ = full_tx.send(());
                }
                Poll::Event(n)
            })
            .unwrap();
            full_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            worker.stop();
            assert_eq!(count.load(Ordering::Acquire), CAPACITY + 1);
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(
                worker.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ));
            worker.stop();
        }

        #[test]
        fn idle_worker_can_be_dropped() {
            let (tx, rx) = mpsc::sync_channel(1);
            let worker = Worker::<()>::start(move || {
                let _ = tx.try_send(());
                Poll::Idle
            })
            .unwrap();
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
            drop(worker);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_start_remains_disabled_without_authenticated_lan() {
        assert_eq!(
            request_start(),
            Err(StartError::AuthenticatedLanUnavailable)
        );
    }
}
