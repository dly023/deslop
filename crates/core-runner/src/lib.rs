//! Orchestration engine dispatching check, gate, doctor, and init across language packs.

mod doctor_init;
pub mod pack;
pub mod runner;
pub mod selftest;
mod selftest_fixtures;
pub mod step_exec;
pub mod stop_gate;
