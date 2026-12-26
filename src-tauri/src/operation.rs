use crate::models::PLATFORMS;
use std::sync::atomic::{AtomicUsize, Ordering};

const BUSY: &str = "正在同步或保存数据，请完成后再试";
const EXCLUSIVE: usize = usize::MAX;

/// A bit per active platform. Local mutations and other operations reserve all
/// bits, so no lock or database guard is held while waiting for the network.
#[derive(Default)]
pub struct OperationGate(AtomicUsize);

pub struct OperationGuard<'a>(&'a AtomicUsize, usize);

impl OperationGate {
    pub fn enter(&self) -> Result<OperationGuard<'_>, String> {
        self.0
            .compare_exchange(0, EXCLUSIVE, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| BUSY.to_string())?;
        Ok(OperationGuard(&self.0, EXCLUSIVE))
    }

    pub fn enter_sync(&self, platform: &str) -> Result<OperationGuard<'_>, String> {
        let index = PLATFORMS
            .iter()
            .position(|&p| p == platform)
            .ok_or("不支持的平台")?;
        let bit = 1usize << index;
        self.0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active & bit == 0 && active.count_ones() < 2).then_some(active | bit)
            })
            .map_err(|_| BUSY.to_string())?;
        Ok(OperationGuard(&self.0, bit))
    }
}

impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_and(!self.1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prevents_overlapping_operations_and_releases_on_drop() {
        let gate = OperationGate::default();
        let guard = gate.enter().unwrap();
        assert!(gate.enter().is_err());
        assert!(gate.enter_sync("qoj").is_err());
        drop(guard);
        assert!(gate.enter().is_ok());
    }

    #[test]
    fn allows_two_different_platforms_but_keeps_mutations_exclusive() {
        let gate = OperationGate::default();
        let first = gate.enter_sync("atcoder").unwrap();
        assert!(gate.enter_sync("atcoder").is_err());
        let second = gate.enter_sync("qoj").unwrap();
        assert!(gate.enter_sync("codeforces").is_err());
        drop(first);
        assert!(gate.enter_sync("codeforces").is_ok());
        assert!(gate.enter().is_err());
        assert!(gate.enter_sync("qoj").is_err());
        drop(second);
        assert!(gate.enter().is_ok());
    }
}
