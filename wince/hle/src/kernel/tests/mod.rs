//! Kernel unit tests. They run real wince-core ARM code through the scheduler with a test-only thunk resolver.

pub(crate) mod util;

mod audit;
mod mapping;
mod memory;
mod sched;
mod sync;
mod time;
