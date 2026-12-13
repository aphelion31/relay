//! Purpose: Midtrans HTTP notification protocol: payload parsing and SHA-512 signature checks.
//! Caller: apps/server (routes/midtrans.rs).
//! Dependencies: sha2, subtle. No I/O.
//! Main functions: verify, Notification.
//! Side effects: None.
