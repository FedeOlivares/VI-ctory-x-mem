//! Deferred return of freed single-view descriptor slots to the title's pool.
//!
//! `desc_view_pool_free(slot)` pushes a freed slot back onto a lock-free LIFO
//! free list with no frame delay or GPU fence, so the next allocation can
//! overwrite that slot's descriptor while earlier submitted command lists are
//! still sampling it on the GPU.
//!
//! Detouring `desc_view_pool_free` holds each freed slot for [`FRAMES`] frames
//! plus completion of all host submissions started by then before calling the
//! original push and marking the slot changed in [`crate::port_descriptors`].
//! Until that push runs, the title cannot reallocate the slot and its host
//! descriptor stays valid for in-flight GPU work.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Frames that must begin after a free before its GPU submission stamp is taken.
const FRAMES: u64 = 3;

/// Hard cap on queued slots (the title's pool holds 327,680; draining past
/// this limit prevents pool exhaustion if frames stop advancing).
const LIMIT: usize = 65_536;

struct Waiting {
    slot: u64,
    frame: u64,
    stamp: u64,
}

static QUEUE: Mutex<VecDeque<Waiting>> = Mutex::new(VecDeque::new());
static PUSH: AtomicUsize = AtomicUsize::new(0);
static EARLY_SAID: AtomicU64 = AtomicU64::new(0);

/// Records the trampoline address of the original `desc_view_pool_free`.
pub fn placed(push: usize) {
    PUSH.store(push, Ordering::Release);
}

/// Defers returning `slot` to the title's free list until in-flight GPU work
/// can no longer reference it, and drains any previously deferred slots that
/// are now safe.
pub fn defer(slot: u64) {
    if PUSH.load(Ordering::Acquire) == 0 {
        return;
    }
    let frame = crate::frame::current();
    {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        q.push_back(Waiting {
            slot,
            frame,
            stamp: 0,
        });
    }
    send();
}

/// Drains deferred slots whose frame delay and GPU submission stamp have
/// completed. Called from [`defer`] and once per host submission.
pub(crate) fn send() {
    let push = PUSH.load(Ordering::Acquire);
    if push == 0 {
        return;
    }
    let frame = crate::frame::current();
    let (started, finished) = crate::host::submissions();
    let (ready, early) = drain_ready(
        &mut QUEUE.lock().unwrap_or_else(|e| e.into_inner()),
        frame,
        started,
        finished,
        LIMIT,
    );
    if early > 0 && EARLY_SAID.swap(1, Ordering::Relaxed) == 0 {
        tracing::warn!(
            early,
            limit = LIMIT,
            "slotfree: deferred view-slot queue exceeded limit; returning oldest slots early (said once)"
        );
    }
    if ready.is_empty() {
        return;
    }
    // SAFETY: `push` is the relocated original `desc_view_pool_free(slot)`
    // trampoline, safe to call from any thread for a slot the title gave up.
    let push: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(push) };
    for slot in ready {
        push(slot);
        // Mark after pushing so the descriptor tracker observes the free-list
        // link (non-VIEW_TAG) or any view written immediately after reuse.
        crate::port_descriptors::mark(slot);
    }
}

fn drain_ready(
    q: &mut VecDeque<Waiting>,
    frame: u64,
    started: u64,
    finished: u64,
    limit: usize,
) -> (Vec<u64>, u64) {
    if q.is_empty() {
        return (Vec::new(), 0);
    }
    for w in q.iter_mut() {
        if w.stamp != 0 {
            continue;
        }
        if frame < w.frame + FRAMES {
            break;
        }
        w.stamp = started.max(1);
    }
    let mut ready = Vec::new();
    let mut early = 0u64;
    while let Some(w) = q.front() {
        let over = q.len() > limit;
        let not_done = w.stamp == 0 || finished < w.stamp;
        if !over && not_done {
            break;
        }
        if over && not_done {
            early += 1;
        }
        ready.push(w.slot);
        q.pop_front();
    }
    (ready, early)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_three_frames_and_gpu_completion() {
        let mut q = VecDeque::new();
        q.push_back(Waiting {
            slot: 0x1000,
            frame: 10,
            stamp: 0,
        });
        q.push_back(Waiting {
            slot: 0x1020,
            frame: 11,
            stamp: 0,
        });

        // Frame 12 (< 10 + 3): nothing stamped or drained.
        let (r, e) = drain_ready(&mut q, 12, 5, 5, LIMIT);
        assert!(r.is_empty() && e == 0);
        assert_eq!(q[0].stamp, 0);

        // Frame 13: first slot gets stamped with started=7, not yet finished (finished=6).
        let (r, e) = drain_ready(&mut q, 13, 7, 6, LIMIT);
        assert!(r.is_empty() && e == 0);
        assert_eq!(q[0].stamp, 7);
        assert_eq!(q[1].stamp, 0);

        // Once GPU reaches stamp 7, first slot drains while second waits for frame 14.
        let (r, e) = drain_ready(&mut q, 13, 8, 7, LIMIT);
        assert_eq!(r, vec![0x1000]);
        assert_eq!(e, 0);
        assert_eq!(q.len(), 1);

        // Frame 14 with GPU already at started=9 drains second slot immediately.
        let (r, e) = drain_ready(&mut q, 14, 9, 9, LIMIT);
        assert_eq!(r, vec![0x1020]);
        assert_eq!(e, 0);
        assert!(q.is_empty());
    }

    #[test]
    fn enforces_limit_by_draining_oldest_early() {
        let mut q = VecDeque::new();
        for i in 0..4u64 {
            q.push_back(Waiting {
                slot: 0x2000 + i * 32,
                frame: 1,
                stamp: 0,
            });
        }
        let (r, early) = drain_ready(&mut q, 1, 1, 0, 2);
        assert_eq!(r, vec![0x2000, 0x2020]);
        assert_eq!(early, 2);
        assert_eq!(q.len(), 2);
    }
}
