//! Reminders: which popup reminders are due, and showing them as OS
//! notifications. See `docs/superpowers/specs/2026-12-23-takt-reminders-design.md`.
//!
//! `popups`, `scheduler`, `ledger` and `text` are pure and tested with an
//! injected clock. `service` is the GPUI side.

pub mod ledger;
pub mod popups;
pub mod scheduler;
pub mod service;
pub mod text;

pub use ledger::Ledger;
pub use scheduler::{EventRef, GRACE, Reminder, Scheduler, plan};
pub use text::{ToastText, toast_text};
