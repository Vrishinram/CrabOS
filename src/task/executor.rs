use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

use crate::arch::io::{cli, sti, sti_hlt};
use crate::arch::pit;
use crate::drivers::console;
use crate::sync::IrqSpinLock;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Ready,
    Running,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskState::Ready => "ready",
            TaskState::Running => "running",
        }
    }
}

#[derive(Clone)]
pub struct TaskInfo {
    pub id: u64,
    pub name: String,
    pub protected: bool,
    pub state: TaskState,
    pub polls: u64,
}

struct TaskSlot {
    id: u64,
    name: String,
    protected: bool,
    state: TaskState,
    polls: u64,
    killed: bool,
    future: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_WAKE_MS: AtomicU64 = AtomicU64::new(u64::MAX);
static POLL_REQUESTED: AtomicBool = AtomicBool::new(true);
static TOTAL_POLLS: AtomicU64 = AtomicU64::new(0);
static IDLE_CYCLES: AtomicU64 = AtomicU64::new(0);
static TASKS: IrqSpinLock<Vec<TaskSlot>> = IrqSpinLock::new(Vec::new());

fn noop_clone(_: *const ()) -> RawWaker {
    RawWaker::new(core::ptr::null(), &NOOP_VTABLE)
}
fn noop(_: *const ()) {}

static NOOP_VTABLE: RawWakerVTable = RawWakerVTable::new(noop_clone, noop, noop, noop);

fn noop_waker() -> Waker {
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &NOOP_VTABLE)) }
}

pub fn spawn<F>(name: String, protected: bool, future: F) -> u64
where
    F: Future<Output = ()> + Send + 'static,
{
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let slot = TaskSlot {
        id,
        name,
        protected,
        state: TaskState::Ready,
        polls: 0,
        killed: false,
        future: Some(Box::pin(future)),
    };
    TASKS.lock().push(slot);
    POLL_REQUESTED.store(true, Ordering::Release);
    id
}

pub fn kill(id: u64) -> Result<(), &'static str> {
    let mut tasks = TASKS.lock();
    let Some(pos) = tasks.iter().position(|t| t.id == id) else {
        return Err("task not found");
    };
    if tasks[pos].protected {
        return Err("cannot kill protected system task");
    }
    tasks[pos].killed = true;
    // If the task is not currently executing, drop it immediately
    if tasks[pos].future.is_some() {
        tasks.remove(pos);
    }
    Ok(())
}

pub fn list_tasks() -> Vec<TaskInfo> {
    let tasks = TASKS.lock();
    tasks
        .iter()
        .filter(|t| !t.killed)
        .map(|t| TaskInfo {
            id: t.id,
            name: t.name.clone(),
            protected: t.protected,
            state: t.state,
            polls: t.polls,
        })
        .collect()
}

pub fn cpu_stats() -> (u64, u64) {
    (
        TOTAL_POLLS.load(Ordering::Relaxed),
        IDLE_CYCLES.load(Ordering::Relaxed),
    )
}

#[inline]
pub fn register_wake_deadline(deadline_ms: u64) {
    NEXT_WAKE_MS.fetch_min(deadline_ms, Ordering::Release);
}

#[inline]
pub fn request_poll() {
    POLL_REQUESTED.store(true, Ordering::Release);
}

pub struct SleepFuture {
    wake_at_ms: u64,
}

impl Future for SleepFuture {
    type Output = ();

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        if pit::uptime_ms() >= self.wake_at_ms {
            Poll::Ready(())
        } else {
            register_wake_deadline(self.wake_at_ms);
            Poll::Pending
        }
    }
}

pub fn sleep_ms(ms: u64) -> SleepFuture {
    SleepFuture {
        wake_at_ms: pit::uptime_ms().saturating_add(ms),
    }
}

pub struct YieldFuture {
    yielded: bool,
}

impl Future for YieldFuture {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        if self.yielded {
            Poll::Ready(())
        } else {
            self.yielded = true;
            request_poll();
            Poll::Pending
        }
    }
}

#[allow(dead_code)]
pub fn yield_now() -> YieldFuture {
    YieldFuture { yielded: false }
}

pub fn run() -> ! {
    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);

    loop {
        // Reset wake deadline before sweeping all tasks
        POLL_REQUESTED.store(false, Ordering::Release);
        NEXT_WAKE_MS.store(u64::MAX, Ordering::Release);

        let ids: Vec<u64> = {
            let tasks = TASKS.lock();
            tasks.iter().filter(|t| !t.killed).map(|t| t.id).collect()
        };

        for id in ids {
            let mut fut_opt = {
                let mut tasks = TASKS.lock();
                match tasks.iter_mut().find(|t| t.id == id && !t.killed) {
                    Some(slot) => {
                        slot.state = TaskState::Running;
                        slot.polls += 1;
                        slot.future.take()
                    }
                    None => None,
                }
            };

            let Some(mut fut) = fut_opt.take() else {
                continue;
            };

            TOTAL_POLLS.fetch_add(1, Ordering::Relaxed);
            let poll_res = fut.as_mut().poll(&mut cx);

            let mut tasks = TASKS.lock();
            if let Some(pos) = tasks.iter().position(|t| t.id == id) {
                match poll_res {
                    Poll::Ready(()) => {
                        tasks.remove(pos);
                    }
                    Poll::Pending if tasks[pos].killed => {
                        tasks.remove(pos);
                    }
                    Poll::Pending => {
                        tasks[pos].state = TaskState::Ready;
                        tasks[pos].future = Some(fut);
                    }
                }
            }
        }

        // Sleep CPU via atomic sti;hlt when no events are pending
        cli();
        let now = pit::uptime_ms();
        let wake = NEXT_WAKE_MS.load(Ordering::Acquire);
        let should_run = POLL_REQUESTED.load(Ordering::Acquire)
            || console::has_input()
            || now >= wake;
        if should_run {
            sti();
        } else {
            IDLE_CYCLES.fetch_add(1, Ordering::Relaxed);
            sti_hlt();
        }
    }
}
