use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub(super) const DOWNLOAD_REPORT_PERIOD: Duration = Duration::from_secs(1);
const ROLLING_INTERVALS: usize = 3;

pub(super) struct DownloadRate {
    samples: VecDeque<(Instant, u64)>,
}

impl DownloadRate {
    pub(super) fn new(started: Instant) -> Self {
        Self {
            samples: VecDeque::from([(started, 0)]),
        }
    }

    pub(super) fn sample(&mut self, now: Instant, bytes: u64) -> f64 {
        let (old_at, old_bytes) = self.samples[0];
        let elapsed = now.duration_since(old_at).as_secs_f64();
        let rate = if elapsed > 0.0 {
            bytes.saturating_sub(old_bytes) as f64 / elapsed
        } else {
            0.0
        };
        self.samples.push_back((now, bytes));
        if self.samples.len() > ROLLING_INTERVALS {
            self.samples.pop_front();
        }
        rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_uses_actual_elapsed_time_and_stalls_decay_to_zero() {
        let start = Instant::now();
        let mut meter = DownloadRate::new(start);
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(meter.sample(at(1_250), 10_000_000), 8_000_000.0);
        assert_eq!(meter.sample(at(2_500), 20_000_000), 8_000_000.0);
        assert_eq!(meter.sample(at(3_750), 30_000_000), 8_000_000.0);
        assert!((meter.sample(at(5_000), 30_000_000) - 20_000_000.0 / 3.75).abs() < 1.0);
        assert!((meter.sample(at(6_250), 30_000_000) - 10_000_000.0 / 3.75).abs() < 1.0);
        assert_eq!(meter.sample(at(7_500), 30_000_000), 0.0);
    }

    #[test]
    fn genuinely_fast_transfers_are_not_capped() {
        let start = Instant::now();
        let mut meter = DownloadRate::new(start);
        assert_eq!(
            meter.sample(start + DOWNLOAD_REPORT_PERIOD, 180_000_000),
            180_000_000.0
        );
    }
}
