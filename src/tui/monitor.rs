//! Client-side telemetry history: none of this goes through the daemon.

/// Samples per series: the telemetry tick is 1.5 s, so 200 ≈ 5 min.
pub const HISTORY_LEN: usize = 200;

/// Temperature (°C) at which the status bar warns.
pub const TEMP_WARN_C: f32 = 90.0;

/// Fixed-size ring buffer: when full, it drops the oldest sample.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ring(Vec<u64>);

impl Ring {
    pub fn push(&mut self, v: u64) {
        if self.0.len() >= HISTORY_LEN {
            self.0.remove(0);
        }
        self.0.push(v);
    }

    /// The last `n` samples (what fits in the sparkline width).
    pub fn tail(&self, n: usize) -> &[u64] {
        &self.0[self.0.len().saturating_sub(n)..]
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn max(&self) -> u64 {
        self.0.iter().copied().max().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Monitor {
    pub cpu: Ring,
    pub gpu: Ring,
    pub fans: [Ring; 3],
    /// Battery draw in tenths of a watt.
    pub power: Ring,
}

impl Monitor {
    pub fn sample(&mut self, cpu: Option<f32>, gpu: Option<f32>, rpms: [Option<u32>; 3], power_uw: Option<u64>) {
        if let Some(t) = cpu {
            self.cpu.push(t.max(0.0).round() as u64);
        }
        if let Some(t) = gpu {
            self.gpu.push(t.max(0.0).round() as u64);
        }
        for (ring, rpm) in self.fans.iter_mut().zip(rpms) {
            if let Some(r) = rpm {
                ring.push(r as u64);
            }
        }
        if let Some(uw) = power_uw {
            self.power.push(uw / 100_000);
        }
    }

    pub fn has_data(&self) -> bool {
        !(self.cpu.is_empty() && self.gpu.is_empty() && self.power.is_empty() && self.fans.iter().all(Ring::is_empty))
    }
}

/// "2 h 05 min" o "45 min".
pub fn fmt_minutes(m: u32) -> String {
    if m >= 60 { format!("{} h {:02} min", m / 60, m % 60) } else { format!("{m} min") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_drops_oldest_and_tails() {
        let mut r = Ring::default();
        for i in 0..(HISTORY_LEN as u64 + 5) {
            r.push(i);
        }
        assert_eq!(r.tail(1000).len(), HISTORY_LEN);
        assert_eq!(r.tail(1000)[0], 5);
        assert_eq!(r.tail(2), [HISTORY_LEN as u64 + 3, HISTORY_LEN as u64 + 4]);
        assert_eq!(r.max(), HISTORY_LEN as u64 + 4);
        assert!(Ring::default().tail(3).is_empty());
    }

    #[test]
    fn sample_skips_missing_sensors() {
        let mut m = Monitor::default();
        assert!(!m.has_data());
        m.sample(Some(61.4), None, [Some(2500), None, None], Some(12_340_000));
        assert_eq!((m.cpu.tail(9), m.fans[0].tail(9), m.power.tail(9)), (&[61][..], &[2500][..], &[123][..]));
        assert!(m.gpu.is_empty() && m.fans[1].is_empty() && m.has_data());
    }

    #[test]
    fn minutes_format() {
        assert_eq!((fmt_minutes(45).as_str(), fmt_minutes(125).as_str()), ("45 min", "2 h 05 min"));
    }
}
