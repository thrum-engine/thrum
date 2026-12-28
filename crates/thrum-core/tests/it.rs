//! The package's integration tests, one module a file, built into one program. Declare a new test file here.

// Counts only inside `thrum_test_support::allocations::count`, on the thread that calls it.
#[global_allocator]
static ALLOCATOR: thrum_test_support::CountingAllocator = thrum_test_support::CountingAllocator;

mod a1_schedule;
mod clock;
mod clock_spans;
mod deferred_undo_cost;
mod display_phase;
mod g2_edit_ownership;
mod g2_runtime;
mod g2s_chunked_kernel;
mod profile_resources;
mod rewind_publication;
// Test files that sit in `support/` beside the profile game and the workload they share.
mod support {
    mod profile_game;
    mod profile_refusal;
    mod v1_workload;
    mod workload_test;
    mod world_digest;
}
mod driven_world;
mod error_types;
mod world_image;
mod world_image_untrusted;
mod world_lifecycle;

// Tests that measure a crossover need exclusive use of the requested hands.
fn reserve() -> std::sync::MutexGuard<'static, ()> {
    static TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TEST.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
