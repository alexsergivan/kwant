//! The allocator, seen from kwant.

/// Hands memory the allocator holds but nothing uses back to the system. glibc keeps what a
/// thread freed in that thread's arena, so a burst of work (a full Find a tool sync parsing the
/// registry, the pool's connections and their parsed schemas once they close) leaves it resident
/// until this runs: CI measured ~12 MB still resident 30 s after a 75,000-entry sync. Elsewhere
/// (macOS, musl) a no-op.
pub fn give_back_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only walks glibc's own arenas and releases free pages; it takes a
    // plain integer and touches no memory of ours.
    unsafe {
        libc::malloc_trim(0);
    }
}
