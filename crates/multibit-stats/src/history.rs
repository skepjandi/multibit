//! Ring buffer of 1 Hz performance samples, built from raw readings.

use serde::Serialize;
use std::collections::VecDeque;

/// One hour at 1 Hz.
pub const CAPACITY: usize = 3600;

/// Raw data from a [`crate::DataSource`]. Byte fields are deltas since the previous reading.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub cpu: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub disk_read_bytes: Option<u64>,
    pub disk_write_bytes: Option<u64>,
    /// Used percentage of the fullest disk.
    pub disk_used_percent: Option<f32>,
    /// Hottest temperature sensor in °C.
    pub temperature: Option<f32>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Sample {
    pub t: u64,
    pub cpu: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub net_rx_per_sec: u64,
    pub net_tx_per_sec: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_read_per_sec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_write_per_sec: Option<u64>,
    #[serde(skip)]
    pub disk_used_percent: Option<f32>,
    #[serde(skip)]
    pub temperature: Option<f32>,
}

#[derive(Debug)]
pub struct History {
    samples: VecDeque<Sample>,
    capacity: usize,
    last_time: Option<f64>,
}

impl Default for History {
    fn default() -> Self {
        Self::new(CAPACITY)
    }
}

fn rate(bytes: u64, elapsed: f64) -> u64 {
    (bytes as f64 / elapsed).round() as u64
}

impl History {
    pub fn new(capacity: usize) -> Self {
        Self {
            samples: VecDeque::with_capacity(capacity.min(CAPACITY)),
            capacity: capacity.max(1),
            last_time: None,
        }
    }

    /// Turn a reading taken at `now` (unix seconds) into a sample. The first reading only
    /// primes the baseline (its deltas span an unknown interval) and yields `None`, as does a
    /// reading whose clock did not advance.
    pub fn record(&mut self, now: f64, reading: &Reading) -> Option<Sample> {
        let previous = self.last_time.replace(now)?;
        let elapsed = now - previous;
        if elapsed <= 0.0 {
            self.last_time = Some(previous);
            return None;
        }
        let sample = Sample {
            t: now.max(0.0) as u64,
            cpu: reading.cpu,
            memory_used: reading.memory_used,
            memory_total: reading.memory_total,
            net_rx_per_sec: rate(reading.net_rx_bytes, elapsed),
            net_tx_per_sec: rate(reading.net_tx_bytes, elapsed),
            disk_read_per_sec: reading.disk_read_bytes.map(|b| rate(b, elapsed)),
            disk_write_per_sec: reading.disk_write_bytes.map(|b| rate(b, elapsed)),
            disk_used_percent: reading.disk_used_percent,
            temperature: reading.temperature,
        };
        if self.samples.len() == self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(sample.clone());
        Some(sample)
    }

    /// Samples with `t >= from`, oldest first.
    pub fn since(&self, from: u64) -> Vec<Sample> {
        self.samples
            .iter()
            .filter(|s| s.t >= from)
            .cloned()
            .collect()
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(rx: u64) -> Reading {
        Reading {
            cpu: 10.0,
            memory_used: 5,
            memory_total: 10,
            net_rx_bytes: rx,
            disk_read_bytes: Some(2000),
            ..Reading::default()
        }
    }

    #[test]
    fn first_reading_only_primes() {
        let mut h = History::new(10);
        assert!(h.record(100.0, &reading(999)).is_none());
        assert!(h.is_empty());
        let s = h.record(101.0, &reading(500)).unwrap();
        assert_eq!(
            (s.t, s.net_rx_per_sec, s.disk_read_per_sec),
            (101, 500, Some(2000))
        );
        assert_eq!(s.disk_write_per_sec, None);
    }

    #[test]
    fn rates_scale_with_elapsed_time() {
        let mut h = History::new(10);
        h.record(100.0, &reading(0));
        let s = h.record(102.0, &reading(1000)).unwrap();
        assert_eq!(s.net_rx_per_sec, 500);
        assert_eq!(s.disk_read_per_sec, Some(1000));
    }

    #[test]
    fn non_advancing_clock_is_skipped() {
        let mut h = History::new(10);
        h.record(100.0, &reading(0));
        assert!(h.record(100.0, &reading(1)).is_none());
        assert!(h.record(99.0, &reading(1)).is_none());
        assert!(h.record(101.0, &reading(1)).is_some());
    }

    #[test]
    fn ring_drops_oldest_and_since_filters() {
        let mut h = History::new(3);
        for t in 0..6 {
            h.record(t as f64, &reading(1));
        }
        // t=0 primes; samples 1..=5 recorded, capacity 3 keeps 3,4,5.
        let all = h.since(0);
        assert_eq!(all.iter().map(|s| s.t).collect::<Vec<_>>(), vec![3, 4, 5]);
        assert_eq!(h.since(5).len(), 1);
        assert_eq!(h.len(), 3);
    }

    #[test]
    fn serialization_omits_internal_and_missing_fields() {
        let mut h = History::new(2);
        h.record(0.0, &Reading::default());
        let s = h.record(1.0, &Reading::default()).unwrap();
        let v = serde_json::to_value(&s).unwrap();
        assert!(v.get("disk_read_per_sec").is_none());
        assert!(v.get("temperature").is_none());
        assert!(v.get("net_rx_per_sec").is_some());
    }
}
