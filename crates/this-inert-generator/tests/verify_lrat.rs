//! Run the example's regression suite under ordinary cargo test, without
//! requiring either external proof checker or launching a solver.
#[allow(dead_code)] // Only the example entry point is unused in this target.
#[path = "../examples/verify_lrat/main.rs"]
mod cli;
