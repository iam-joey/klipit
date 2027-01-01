//! The five steps of a job, in order, and `probe`, which comes before a job is made. Each reads what it needs from the store, works in its own folder, writes what it made
//! back to the store and returns a small JSON answer.

pub mod aiedit;
pub mod broll;
pub mod clean;
pub mod faceless;
pub mod fetch;
pub mod finish;
pub mod hooks;
pub mod pick;
pub mod pieces;
pub mod probe;
pub mod render;
pub mod transcript;
