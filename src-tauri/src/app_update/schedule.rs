use std::future::Future;
use std::time::Duration;

use tokio::time::{Instant, MissedTickBehavior, interval_at};

const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

pub(super) async fn hourly<Check: Future<Output = ()>>(mut check: impl FnMut() -> Check) {
    let mut timer = interval_at(Instant::now() + CHECK_INTERVAL, CHECK_INTERVAL);
    timer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        timer.tick().await;
        check().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{runtime::Builder, sync::mpsc, task, time};

    #[test]
    fn checks_hourly_without_replaying_missed_ticks_and_can_be_cancelled() {
        Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
            .block_on(async {
                let (send, mut received) = mpsc::unbounded_channel();
                let start = Instant::now();
                let scheduled = task::spawn(hourly(move || {
                    send.send(Instant::now()).unwrap();
                    std::future::ready(())
                }));
                task::yield_now().await;

                let second = Duration::from_secs(1);
                time::advance(CHECK_INTERVAL - second).await;
                assert!(received.try_recv().is_err());
                time::advance(second).await;
                assert_eq!(received.recv().await, Some(start + CHECK_INTERVAL));

                time::advance(CHECK_INTERVAL).await;
                assert_eq!(received.recv().await, Some(start + CHECK_INTERVAL * 2));
                time::advance(CHECK_INTERVAL * 3).await;
                assert_eq!(received.recv().await, Some(start + CHECK_INTERVAL * 5));
                time::advance(CHECK_INTERVAL - second).await;
                assert!(received.try_recv().is_err());

                scheduled.abort();
                assert!(scheduled.await.unwrap_err().is_cancelled());
                time::advance(CHECK_INTERVAL).await;
                assert_eq!(received.recv().await, None);
            });
    }
}
