use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static USED: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn restrict_worker() {
    LIMIT.store(1536 << 20, Relaxed);
}
pub fn used() -> usize {
    USED.load(Relaxed)
}
pub fn peak() -> usize {
    PEAK.load(Relaxed)
}

struct Budget;
#[global_allocator]
static ALLOCATOR: Budget = Budget;

// Every allocation uses System with its original layout. The process aborts above the limit
// set by restrict_worker.
unsafe impl GlobalAlloc for Budget {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let used = USED
            .fetch_add(layout.size(), Relaxed)
            .saturating_add(layout.size());
        if used > LIMIT.load(Relaxed) {
            std::process::abort();
        }
        PEAK.fetch_max(used, Relaxed);
        let ptr = unsafe { System.alloc(layout) };
        if ptr.is_null() {
            USED.fetch_sub(layout.size(), Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        USED.fetch_sub(layout.size(), Relaxed);
    }
}
