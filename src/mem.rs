use std::alloc::{alloc, dealloc, Layout};

use crate::cli::Pages;

const SMALL_PAGE: usize = 4 << 10; // 4 KiB
const HUGE_PAGE: usize = 2 << 20; // 2 MiB

/// A `u32` buffer aligned to the chosen page size, optionally backed by
/// transparent huge pages. Every slot starts at 0.
pub struct Buf {
    ptr: *mut u32,
    len: usize,     // Number of u32 slots (not bytes).
    layout: Layout, // Size and alignment used for alloc; dealloc needs the same.
}

impl Buf {
    /// Allocates `len` zeroed slots aligned to `pages`. For `Pages::Huge` the
    /// region is marked `MADV_HUGEPAGE` before its first write, since the
    /// kernel picks a page's size when the page is first touched.
    pub fn new(len: usize, pages: Pages) -> Result<Buf, String> {
        let align = match pages {
            Pages::Small => SMALL_PAGE,
            Pages::Huge => HUGE_PAGE,
        };

        // Size in bytes, rounded up to whole pages so no partial page is left.
        if len == 0 {
            return Err("Buf::new: len must be > 0".into());
        }
        let bytes = (len * std::mem::size_of::<u32>()).next_multiple_of(align);
        let layout = Layout::from_size_align(bytes, align).map_err(|e| e.to_string())?;

        // SAFETY: layout has non-zero size (len > 0 checked above).
        let ptr = unsafe { alloc(layout) } as *mut u32;
        if ptr.is_null() {
            return Err(format!("Buf::new: alloc of {bytes} bytes failed"));
        }

        // THP in "madvise" mode only backs regions that ask for it; the hint is
        // harmless in "always" mode and has no effect in "never" mode.
        if let Pages::Huge = pages {
            // SAFETY: ptr..ptr+bytes is exactly our allocation and is 2 MiB aligned.
            let rc = unsafe { libc::madvise(ptr.cast(), bytes, libc::MADV_HUGEPAGE) };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                // SAFETY: ptr came from alloc with this layout and is not used again.
                unsafe { dealloc(ptr.cast(), layout) };
                return Err(format!("madvise: {err}"));
            }
        }

        // Write every slot once: it initializes the memory (alloc returns
        // uninitialized bytes) and faults the pages in now, outside any timing.
        // SAFETY: ptr is valid for `len` u32 writes.
        for i in 0..len {
            unsafe { ptr.add(i).write(0) };
        }

        Ok(Buf { ptr, len, layout })
    }

    pub fn as_mut_slice(&mut self) -> &mut [u32] {
        // SAFETY: ptr is valid for `len` initialized u32s (all written in new),
        // and &mut self guarantees no other reference to the buffer exists.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    pub fn as_slice(&self) -> &[u32] {
        // SAFETY: same as above; &self allows only shared (read-only) access.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for Buf {
    fn drop(&mut self) {
        // SAFETY: ptr came from alloc with self.layout, and drop runs only once.
        unsafe { dealloc(self.ptr.cast(), self.layout) }
    }
}

pub fn anon_huge_kib() -> Option<u64> {
    let file = "/proc/self/smaps_rollup";
    let data = std::fs::read_to_string(file).ok()?;
    let line = data.lines().find(|l| l.starts_with("AnonHugePages:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}
