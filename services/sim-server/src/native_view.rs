//! Opt-in local operator snapshot bridge. Never used by lockstep or benchmarks.
//! Only region zero is exported; the coordinator owns filesystem IO.
use std::sync::{Arc, Mutex};
use std::path::Path;
use vera20k_core::sim::{runtime::SimRuntime, snapshot::GameSnapshot};

pub const MAX_BYTES: usize = 64 * 1024 * 1024;
pub const INTERVAL: u64 = 30;
pub const NAME: &str = "native-view.bin";
const MARKER: &str = "federation-native-view-v1";

#[derive(Clone, Default)]
pub struct Latest(Arc<Mutex<Option<Vec<u8>>>>);

pub(crate) struct Capture {
    pub latest: Latest,
    pub map_hash: u64,
    pub rules_hash: u64,
}

impl Capture {
    pub(crate) fn publish(&self, runtime: &SimRuntime, frame: u64) {
        if frame % INTERVAL != 0 { return; }
        // No reader waits on an owner, and no queue can grow if the
        // coordinator or graphical client falls behind.
        let Ok(slot) = self.latest.0.try_lock() else { return; };
        if slot.is_some() { return; }
        drop(slot);
        let bytes = GameSnapshot::save_validated_with_presentation(
            &runtime.simulation, self.map_hash,
            self.rules_hash,
            MARKER, 0, &[], &[], None, None, None, None);
        match bytes {
            Ok(bytes) if bytes.len() <= MAX_BYTES => {
                if let Ok(mut slot) = self.latest.0.try_lock() { *slot = Some(bytes); }
            }
            Ok(bytes) => eprintln!("native view exceeds cap: {} bytes", bytes.len()),
            Err(e) => eprintln!("native view encode failed: {e}"),
        }
    }
}

impl Latest {
    /// Single trusted local writer and read-only client. An unsuccessful
    /// replacement retains the previous complete file; the next frame retries.
    pub fn flush(&self, directory: &Path) -> Result<bool, String> {
        let bytes = match self.0.try_lock() {
            Ok(mut slot) => slot.take(),
            Err(_) => None,
        };
        let Some(bytes) = bytes else { return Ok(false); };
        let pending = directory.join("native-view.tmp");
        std::fs::write(&pending, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(pending, directory.join(NAME)).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latest_only_consumes_once() {
        let latest = Latest::default();
        *latest.0.lock().unwrap() = Some(vec![1, 2]);
        let reader = latest.clone();
        assert_eq!(reader.0.lock().unwrap().take(), Some(vec![1, 2]));
        assert!(latest.0.lock().unwrap().is_none());
    }
}
