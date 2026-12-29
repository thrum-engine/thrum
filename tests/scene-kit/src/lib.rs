//! Frozen integration fixtures for the engine's host, cooked store and renderer.
//! Author games and examples with the public Thrum SDK.
pub mod sky;

// platform-only tests: the live link answers over the Metal off-screen host.
#[cfg(all(feature = "dev-link", target_os = "macos"))]
mod link {
    #[cfg(test)]
    mod tests;
    #[cfg(test)]
    mod saves {
        mod tests;
    }
}
