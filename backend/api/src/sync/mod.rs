pub mod device;
pub mod worker;

pub use worker::SyncWorker;
pub mod sqlite;

pub(crate) const MAX_OUTBOX_RETRIES: i64 = 8;

/// Exponential backoff in seconds (5s, 10s, 20s, 40s, 80s, 160s, 320s, capped at 600s).
pub(crate) fn backoff_seconds(retry_count: i64) -> i64 {
    let shift = retry_count.saturating_sub(1).clamp(0, 10) as u32;
    (5_i64 << shift).min(600)
}

/// Deterministic 64-bit FNV-1a hex digest for change detection across restarts.
pub(crate) fn fnv1a64(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
