use alloc::string::String;
use core::sync::atomic::{AtomicU64, Ordering};

use super::executor::{self, sleep_ms};

static HEARTBEATS: AtomicU64 = AtomicU64::new(0);
static WORKER_OPS: AtomicU64 = AtomicU64::new(0);

pub fn heartbeat_count() -> u64 {
    HEARTBEATS.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub fn worker_ops() -> u64 {
    WORKER_OPS.load(Ordering::Relaxed)
}

pub async fn heartbeat_task() {
    loop {
        sleep_ms(5000).await;
        HEARTBEATS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn spawn_worker(name: String, interval_ms: u64) -> u64 {
    let clamped = interval_ms.clamp(50, 60_000);
    executor::spawn(name, false, async move {
        loop {
            sleep_ms(clamped).await;
            WORKER_OPS.fetch_add(1, Ordering::Relaxed);
        }
    })
}
