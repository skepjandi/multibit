//! Uniform-partitioned FFT convolution (overlap-save), one channel.
//!
//! Output lags the input by exactly one block. Real-input symmetry halves the spectral work.

use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::sync::Arc;

type C = Complex<f32>;

pub struct Convolver {
    block: usize,
    partitions: Vec<Vec<C>>,
    history: Vec<Vec<C>>,
    head: usize,
    input: Vec<f32>,
    output: Vec<f32>,
    pos: usize,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    spectrum: Vec<C>,
    scratch: Vec<C>,
}

/// Block size (and therefore latency) for an impulse response of `len` samples: short responses
/// keep latency low, long ones keep the CPU cost down.
pub fn block_for(len: usize) -> usize {
    match len {
        0..=16_384 => 128,
        16_385..=131_072 => 256,
        _ => 512,
    }
}

impl Convolver {
    pub fn new(impulse: &[f32], block: usize) -> Self {
        let size = block * 2;
        let mut planner = FftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let count = impulse.len().div_ceil(block).max(1);
        let mut partitions = Vec::with_capacity(count);
        let mut scratch = vec![
            C::default();
            forward
                .get_inplace_scratch_len()
                .max(inverse.get_inplace_scratch_len())
        ];
        for chunk in impulse.chunks(block) {
            let mut buf: Vec<C> = chunk.iter().map(|v| C::new(*v, 0.0)).collect();
            buf.resize(size, C::default());
            forward.process_with_scratch(&mut buf, &mut scratch);
            partitions.push(buf);
        }
        if partitions.is_empty() {
            partitions.push(vec![C::default(); size]);
        }
        Self {
            block,
            history: vec![vec![C::default(); size]; partitions.len()],
            partitions,
            head: 0,
            input: vec![0.0; size],
            output: vec![0.0; block],
            pos: 0,
            forward,
            inverse,
            spectrum: vec![C::default(); size],
            scratch,
        }
    }

    pub fn latency(&self) -> usize {
        self.block
    }

    pub fn process(&mut self, samples: &mut [f32]) {
        for sample in samples {
            self.input[self.block + self.pos] = *sample;
            *sample = self.output[self.pos];
            self.pos += 1;
            if self.pos == self.block {
                self.run_block();
                self.pos = 0;
            }
        }
    }

    fn run_block(&mut self) {
        let size = self.block * 2;
        self.head = if self.head == 0 {
            self.history.len() - 1
        } else {
            self.head - 1
        };
        for (slot, value) in self.history[self.head].iter_mut().zip(&self.input) {
            *slot = C::new(*value, 0.0);
        }
        self.forward
            .process_with_scratch(&mut self.history[self.head], &mut self.scratch);

        let half = self.block;
        for bin in 0..=half {
            let mut sum = C::default();
            for (age, part) in self.partitions.iter().enumerate() {
                let slot = (self.head + age) % self.history.len();
                sum += part[bin] * self.history[slot][bin];
            }
            self.spectrum[bin] = sum;
        }
        for bin in 1..half {
            self.spectrum[size - bin] = self.spectrum[bin].conj();
        }
        self.inverse
            .process_with_scratch(&mut self.spectrum, &mut self.scratch);
        let scale = 1.0 / size as f32;
        for (out, value) in self.output.iter_mut().zip(&self.spectrum[self.block..]) {
            *out = value.re * scale;
        }
        self.input.copy_within(self.block.., 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(signal: &[f32], ir: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; signal.len()];
        for (n, o) in out.iter_mut().enumerate() {
            for (k, h) in ir.iter().enumerate() {
                if n >= k {
                    *o += signal[n - k] * h;
                }
            }
        }
        out
    }

    #[test]
    fn matches_direct_convolution_with_one_block_latency() {
        let ir: Vec<f32> = (0..300)
            .map(|i| ((i * 7 % 13) as f32 - 6.0) / 20.0)
            .collect();
        let signal: Vec<f32> = (0..2000)
            .map(|i| ((i * 31 % 17) as f32 - 8.0) / 9.0)
            .collect();
        let expected = direct(&signal, &ir);
        let mut conv = Convolver::new(&ir, 64);
        let mut out = signal.clone();
        // Uneven chunk sizes: callers never align to the block.
        for chunk in out.chunks_mut(37) {
            conv.process(chunk);
        }
        for n in 64..signal.len() {
            assert!((out[n] - expected[n - 64]).abs() < 1e-3, "sample {n}");
        }
        assert!(out[..64].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn unit_impulse_is_a_pure_delay() {
        let mut conv = Convolver::new(&[1.0], 128);
        let mut signal = vec![0.0f32; 512];
        signal[10] = 1.0;
        conv.process(&mut signal);
        assert!((signal[10 + 128] - 1.0).abs() < 1e-5);
        assert!(signal
            .iter()
            .enumerate()
            .all(|(i, v)| i == 138 || v.abs() < 1e-5));
    }
}
