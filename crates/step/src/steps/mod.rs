//! The five steps of a job, in order. Each reads what it needs from the store, works in its own folder, writes what it made
//! back to the store and returns a small JSON answer.

pub mod fetch;
pub mod finish;
pub mod pick;
pub mod render;
pub mod transcript;
