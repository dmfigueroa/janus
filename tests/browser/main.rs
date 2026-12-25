//! Large browser smoke suite driven from Rust via WebDriver (`fantoccini`).
//!
//! Runs against ONE shared in-process `janus-v2` server backed by an in-memory
//! SQLite database and covers only real-browser concerns: CSS layout, browser
//! gestures / custom-element lifecycles, and PWA service-worker behavior.
//!
//! All tests are `#[ignore]` so `cargo test --locked` remains 100% hermetic.
//! Run with:
//! `cargo test --locked --test browser -- --ignored --test-threads=1`

mod gestures;
mod harness;
mod layout;
mod live_sync;
mod pwa;
mod transitions;
