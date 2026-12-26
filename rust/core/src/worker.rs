use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::thread;

type Job = Box<dyn FnOnce() + Send>;

pub struct Worker {
    jobs: Sender<Job>,
}

pub struct Results<T> {
    pub messages: Receiver<T>,
    cancelled: Arc<AtomicBool>,
}

impl<T> Drop for Results<T> {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Worker {
    pub fn new(name: &str) -> std::io::Result<Self> {
        let (jobs, rx) = mpsc::channel::<Job>();
        thread::Builder::new().name(name.into()).spawn(move || {
            for job in rx {
                job();
            }
        })?;
        Ok(Self { jobs })
    }

    pub fn start<T: Send + 'static>(
        &self,
        wake: impl Fn() + Send + 'static,
        task: impl FnOnce(&AtomicBool, &mut dyn FnMut(T) -> bool) + Send + 'static,
    ) -> Results<T> {
        let (tx, messages) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let _ = self.jobs.send(Box::new(move || {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            task(&stop, &mut |message| {
                let sent = tx.send(message).is_ok();
                wake();
                sent
            });
            drop(tx);
            wake();
        }));
        Results {
            messages,
            cancelled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn replacing_an_unread_stream_releases_the_worker() {
        let worker = Worker::new("test").unwrap();

        let stream = worker.start(|| {}, |_, send| while send(1) {});
        assert_eq!(
            stream
                .messages
                .recv_timeout(Duration::from_secs(3))
                .unwrap(),
            1
        );
        drop(stream);
        let next = worker.start(
            || {},
            |_, send| {
                send(2);
            },
        );
        assert_eq!(
            next.messages.recv_timeout(Duration::from_secs(3)).unwrap(),
            2
        );
    }
}
