//! Work that must grow with the input, not with its square: measured as the bytes a call allocates on its own thread,
//! which does not depend on how fast the machine is. Its own test binary, as it counts through the global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use mncf::{atmosphere, patches};

struct Counting;

thread_local! {
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

fn count(n: usize) {
    // try_with: nothing to count while the thread's storage is being torn down
    let _ = ALLOCATED.try_with(|c| c.set(c.get() + n));
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// The bytes `f` allocates on this thread.
fn allocated<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = ALLOCATED.with(Cell::get);
    let out = f();
    (out, ALLOCATED.with(Cell::get) - before)
}

#[test]
fn a_line_of_many_names_allocates_in_proportion_to_it() {
    // each name used to copy the rest of the line: 50,000 names asked for about 2.5 GB in all
    let line = "[]".repeat(50_000) + "\n";
    let (entries, bytes) = allocated(|| atmosphere::parse(&line, Some(&mut Vec::new())).unwrap());
    assert_eq!(entries.len(), 50_000);
    // the entries themselves, and the vector that grows to hold them: a few hundred bytes a name at most
    assert!(bytes < 500 * 50_000, "{} bytes for a line of {}", bytes, line.len());
}

#[test]
fn image_runs_of_many_overlapping_runs_allocate_what_they_write() {
    let mut data = b"PATCH".to_vec();
    for k in 0..256usize {
        data.extend_from_slice(&((0x100 + k) as u32).to_be_bytes()[1..]);
        data.extend_from_slice(&[0, 0, 0xFF, 0xFF, 0xAB]);
    }
    data.extend_from_slice(b"EOF");
    let file = patches::read(&data).unwrap();
    let ((runs, _), bytes) = allocated(|| patches::image_runs(&file.patches[0], 1 << 20));
    // one span from 0 to 255 + 65535; a map entry per byte, as before, took about 16 million entries
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].1.len(), 255 + 0xFFFF);
    assert!(bytes < 1 << 20, "{} bytes", bytes);
}
