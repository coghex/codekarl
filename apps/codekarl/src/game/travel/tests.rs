//! Unit tests for travel graph construction, water steps and Ireland routes.

mod fixtures_and_water;
mod ireland_and_precision;

// Each Ireland search builds a large transient routing graph. Keep these tests
// from multiplying that peak when the application suite runs in parallel.
static IRELAND_SEARCH: std::sync::Mutex<()> = std::sync::Mutex::new(());
