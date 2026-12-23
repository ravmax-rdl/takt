//! Tracked time for takt: entries, the file they are kept in, and what can
//! be worked out from them. No GPUI and no Google; takt's views read it.

mod away;
mod calc;
mod entry;
mod store;

pub use away::{Away, IdleWatch};
pub use calc::*;
pub use entry::{Added, Entry, NewEntry, Origin, Recent};
pub use store::{FILE_NAME, TimeError, TimeStore};
