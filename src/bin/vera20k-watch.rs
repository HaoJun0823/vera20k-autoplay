//! Standalone read-only HLTV-style observation program. The main game owns
//! all player connections; this binary cannot queue player or admin commands.
fn main() -> anyhow::Result<()> {
    #[cfg(any(target_os="windows",target_os="linux",target_os="macos"))]
    { vera20k::dedicated_view::run_observer() }
    #[cfg(not(any(target_os="windows",target_os="linux",target_os="macos")))]
    { anyhow::bail!("dedicated observation is only available on desktop") }
}