//! The running filter chain: compiled [`Step`]s turned into processors, plus offline analysis.

use crate::convolver::{block_for, Convolver};
use crate::dsp::{interpolate_db, loudness_curve, minimum_phase_fir, Delay};
use crate::filter::{Biquad, Filter};
use crate::impulse;
use crate::script::{
    Command, CopyAssignment, CopySource, Delay as DelaySpec, Diagnostic, Severity, Step,
};
use crate::vst::VstInstance;
use rustfft::{num_complex::Complex, FftPlanner};
use std::path::Path;

/// Frames handled per inner pass; also the size of the planar scratch buffers.
const MAX_FRAMES: usize = 2048;

pub struct BuildOptions<'a> {
    /// Playback attenuation in dB (0 or below) that `LoudnessCorrection` compensates for.
    pub volume_db: f64,
    /// Where relative `VSTPlugin` library paths are looked up.
    pub plugin_dir: &'a Path,
}

enum Processor {
    Gain(Vec<(usize, f32)>),
    Filters(Vec<(usize, Biquad)>),
    Delay(Vec<(usize, Delay)>),
    Copy(Vec<CopyAssignment>),
    Convolve(Vec<(usize, Convolver)>),
    Vst {
        plugin: Box<VstInstance>,
        channels: Vec<usize>,
    },
}

pub struct Pipeline {
    channels: usize,
    processors: Vec<Processor>,
    planar: Vec<Vec<f32>>,
    scratch: Vec<f32>,
    latency_samples: usize,
}

fn error(step: &Step, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        file: step.file.clone(),
        line: step.line,
        severity: Severity::Error,
        message: message.into(),
    }
}

impl Pipeline {
    /// Steps that cannot be realised (bad frequency, missing impulse response, plugin failing to
    /// load) are reported and skipped; everything else keeps running.
    pub fn build(
        steps: &[Step],
        sample_rate: u32,
        channels: usize,
        options: &BuildOptions,
    ) -> (Self, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        let mut processors = Vec::new();
        let mut latency = 0usize;
        let fs = f64::from(sample_rate);
        for step in steps {
            match build_step(step, fs, options, &mut latency) {
                Ok(Some(p)) => processors.push(p),
                Ok(None) => {}
                Err(message) => diagnostics.push(error(step, message)),
            }
        }
        let pipeline = Self {
            channels,
            processors,
            planar: vec![vec![0.0; MAX_FRAMES]; channels],
            scratch: vec![0.0; channels.max(1)],
            latency_samples: latency,
        };
        (pipeline, diagnostics)
    }

    /// Algorithmic latency of the chain in frames (convolution blocks and plugin delays).
    pub fn latency_samples(&self) -> usize {
        self.latency_samples
    }

    pub fn is_empty(&self) -> bool {
        self.processors.is_empty()
    }

    /// Processes interleaved frames in place. The result is clamped to full scale; non-finite
    /// samples (an unstable custom IIR) become silence.
    pub fn process(&mut self, interleaved: &mut [f32]) {
        let channels = self.channels;
        if channels == 0 || self.processors.is_empty() {
            return;
        }
        for chunk in interleaved.chunks_mut(MAX_FRAMES * channels) {
            let frames = chunk.len() / channels;
            if frames == 0 {
                break;
            }
            for (i, frame) in chunk.chunks_exact(channels).enumerate() {
                for (c, sample) in frame.iter().enumerate() {
                    self.planar[c][i] = *sample;
                }
            }
            for processor in &mut self.processors {
                run(processor, &mut self.planar, frames, &mut self.scratch);
            }
            for (i, frame) in chunk.chunks_exact_mut(channels).enumerate() {
                for (c, sample) in frame.iter_mut().enumerate() {
                    let v = self.planar[c][i];
                    *sample = if v.is_finite() {
                        v.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
        }
    }
}

fn run(processor: &mut Processor, planar: &mut [Vec<f32>], frames: usize, scratch: &mut [f32]) {
    match processor {
        Processor::Gain(gains) => {
            for (c, g) in gains {
                planar[*c][..frames].iter_mut().for_each(|s| *s *= *g);
            }
        }
        Processor::Filters(filters) => {
            for (c, filter) in filters {
                planar[*c][..frames]
                    .iter_mut()
                    .for_each(|s| *s = filter.process(*s));
            }
        }
        Processor::Delay(delays) => {
            for (c, delay) in delays {
                delay.process(&mut planar[*c][..frames]);
            }
        }
        Processor::Convolve(convolvers) => {
            for (c, convolver) in convolvers {
                convolver.process(&mut planar[*c][..frames]);
            }
        }
        Processor::Copy(assignments) => {
            for i in 0..frames {
                for (c, channel) in planar.iter().enumerate() {
                    scratch[c] = channel[i];
                }
                for a in assignments.iter() {
                    planar[a.target][i] = a
                        .terms
                        .iter()
                        .map(|(factor, source)| match source {
                            CopySource::Channel(c) => *factor as f32 * scratch[*c],
                            CopySource::Constant(v) => (*factor * *v) as f32,
                        })
                        .sum();
                }
            }
        }
        Processor::Vst { plugin, channels } => {
            let mut taken: Vec<Vec<f32>> = channels
                .iter()
                .map(|c| std::mem::take(&mut planar[*c]))
                .collect();
            let mut slices: Vec<&mut [f32]> = taken.iter_mut().map(|v| &mut v[..frames]).collect();
            plugin.process(&mut slices);
            for (c, buffer) in channels.iter().zip(taken) {
                planar[*c] = buffer;
            }
        }
    }
}

fn build_step(
    step: &Step,
    fs: f64,
    options: &BuildOptions,
    latency: &mut usize,
) -> Result<Option<Processor>, String> {
    Ok(Some(match &step.command {
        Command::Preamp(db) => {
            let gain = 10f64.powf(db / 20.0) as f32;
            Processor::Gain(step.channels.iter().map(|c| (*c, gain)).collect())
        }
        Command::Filter(filter) => {
            let coefficients = filter.coefficients(fs).map_err(|e| e.to_string())?;
            Processor::Filters(
                step.channels
                    .iter()
                    .map(|c| (*c, Biquad::new(&coefficients)))
                    .collect(),
            )
        }
        Command::Delay(spec) => {
            let samples = match spec {
                DelaySpec::Ms(ms) => ms * fs / 1000.0,
                DelaySpec::Samples(n) => *n,
            }
            .round() as usize;
            if samples > 10 * fs as usize {
                return Err("delay is longer than 10 seconds".into());
            }
            Processor::Delay(
                step.channels
                    .iter()
                    .map(|c| (*c, Delay::new(samples)))
                    .collect(),
            )
        }
        Command::Copy(assignments) => Processor::Copy(assignments.clone()),
        Command::GraphicEq(points) => fir_processor(
            &step.channels,
            &minimum_phase_fir(&|f| interpolate_db(points, f), fs),
            latency,
        ),
        Command::Loudness(spec) => {
            let points = loudness_curve(
                spec.reference_phon,
                spec.reference_phon + options.volume_db,
                spec.strength,
            );
            fir_processor(
                &step.channels,
                &minimum_phase_fir(&|f| interpolate_db(&points, f), fs),
                latency,
            )
        }
        Command::Convolution(path) => {
            let ir = impulse::load(path)?;
            if f64::from(ir.sample_rate) != fs {
                return Err(format!(
                    "{} has sample rate {} Hz but the device runs at {} Hz",
                    path.display(),
                    ir.sample_rate,
                    fs
                ));
            }
            let block = block_for(ir.channels[0].len());
            *latency = (*latency).max(block);
            let convolvers = step
                .channels
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    (
                        *c,
                        Convolver::new(&ir.channels[i % ir.channels.len()], block),
                    )
                })
                .collect();
            Processor::Convolve(convolvers)
        }
        Command::Vst(spec) => {
            let plugin = VstInstance::load(spec, options.plugin_dir, fs)?;
            *latency += plugin.latency();
            Processor::Vst {
                plugin: Box::new(plugin),
                channels: step.channels.clone(),
            }
        }
    }))
}

fn fir_processor(channels: &[usize], taps: &[f32], latency: &mut usize) -> Processor {
    let block = block_for(taps.len());
    *latency = (*latency).max(block);
    Processor::Convolve(
        channels
            .iter()
            .map(|c| (*c, Convolver::new(taps, block)))
            .collect(),
    )
}

/// Magnitude response of the chain per channel, in dB, at each requested frequency. `Copy`
/// mixing, delays and plugins do not change magnitude per channel and are ignored.
pub fn response(
    steps: &[Step],
    sample_rate: u32,
    channels: usize,
    freqs: &[f64],
    options: &BuildOptions,
) -> Result<Vec<Vec<f64>>, String> {
    let fs = f64::from(sample_rate);
    let mut curves = vec![vec![0.0; freqs.len()]; channels];
    for step in steps {
        let curve: Vec<f64> = match &step.command {
            Command::Preamp(db) => vec![*db; freqs.len()],
            Command::Filter(filter) => {
                let c = match filter {
                    Filter::Biquad { .. } | Filter::Iir { .. } => {
                        filter.coefficients(fs).map_err(|e| e.to_string())
                    }
                };
                match c {
                    Ok(c) => freqs.iter().map(|f| c.magnitude_db(*f, fs)).collect(),
                    Err(_) => continue,
                }
            }
            Command::GraphicEq(points) => {
                freqs.iter().map(|f| interpolate_db(points, *f)).collect()
            }
            Command::Loudness(spec) => {
                let points = loudness_curve(
                    spec.reference_phon,
                    spec.reference_phon + options.volume_db,
                    spec.strength,
                );
                freqs.iter().map(|f| interpolate_db(&points, *f)).collect()
            }
            Command::Convolution(path) => {
                let Ok(ir) = impulse::load(path) else {
                    continue;
                };
                if f64::from(ir.sample_rate) != fs {
                    continue;
                }
                let spectra: Vec<Vec<f64>> = ir
                    .channels
                    .iter()
                    .map(|c| magnitude_db(c, fs, freqs))
                    .collect();
                for (i, channel) in step.channels.iter().enumerate() {
                    for (acc, v) in curves[*channel].iter_mut().zip(&spectra[i % spectra.len()]) {
                        *acc += v;
                    }
                }
                continue;
            }
            Command::Delay(_) | Command::Copy(_) | Command::Vst(_) => continue,
        };
        for channel in &step.channels {
            for (acc, v) in curves[*channel].iter_mut().zip(&curve) {
                *acc += v;
            }
        }
    }
    Ok(curves)
}

/// Magnitude of an impulse response at `freqs`, by FFT and linear interpolation of the bins.
fn magnitude_db(ir: &[f32], fs: f64, freqs: &[f64]) -> Vec<f64> {
    let size = ir.len().next_power_of_two().max(4096);
    let mut buffer: Vec<Complex<f64>> = ir
        .iter()
        .map(|v| Complex::new(f64::from(*v), 0.0))
        .collect();
    buffer.resize(size, Complex::new(0.0, 0.0));
    FftPlanner::<f64>::new()
        .plan_fft_forward(size)
        .process(&mut buffer);
    freqs
        .iter()
        .map(|f| {
            let position = (f / fs * size as f64).clamp(0.0, (size / 2) as f64);
            let low = position.floor() as usize;
            let high = (low + 1).min(size / 2);
            let t = position - low as f64;
            let magnitude = buffer[low].norm() * (1.0 - t) + buffer[high].norm() * t;
            20.0 * magnitude.max(1e-9).log10()
        })
        .collect()
}

/// Logarithmically spaced frequencies from `low` to `high`.
pub fn log_frequencies(low: f64, high: f64, points: usize) -> Vec<f64> {
    let points = points.max(2);
    (0..points)
        .map(|i| low * (high / low).powf(i as f64 / (points - 1) as f64))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{compile_text_plain, Context, DeviceInfo, Stage};

    fn steps(text: &str, channels: usize) -> Vec<Step> {
        let ctx = Context {
            device: DeviceInfo::default(),
            sample_rate: 48_000,
            channels,
            stage: Stage::PostMix,
        };
        let program = compile_text_plain(text, Path::new("."), "t", &ctx);
        assert!(program.diagnostics.is_empty(), "{:?}", program.diagnostics);
        program.steps
    }

    fn options() -> BuildOptions<'static> {
        BuildOptions {
            volume_db: 0.0,
            plugin_dir: Path::new("."),
        }
    }

    fn build(text: &str, channels: usize) -> Pipeline {
        let (p, d) = Pipeline::build(&steps(text, channels), 48_000, channels, &options());
        assert!(d.is_empty(), "{d:?}");
        p
    }

    #[test]
    fn preamp_applies_only_to_selected_channels() {
        let mut p = build("Channel: L\nPreamp: -6.0206 dB\n", 2);
        let mut buf = vec![1.0f32, 1.0, 0.5, 0.5];
        p.process(&mut buf);
        assert!((buf[0] - 0.5).abs() < 1e-4 && buf[1] == 1.0);
        assert!((buf[2] - 0.25).abs() < 1e-4 && buf[3] == 0.5);
    }

    #[test]
    fn copy_reads_the_previous_values() {
        let mut p = build("Copy: L=R R=L\n", 2);
        let mut buf = vec![0.1f32, 0.9, 0.2, 0.8];
        p.process(&mut buf);
        assert_eq!(buf, vec![0.9, 0.1, 0.8, 0.2]);
        let mut p = build("Copy: L=L+0.5*R R=0.25\n", 2);
        let mut buf = vec![0.2f32, 0.4];
        p.process(&mut buf);
        assert!((buf[0] - 0.4).abs() < 1e-6 && (buf[1] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn delay_and_chunking_do_not_change_the_result() {
        let text = "Delay: 3 samples\nFilter: ON PK Fc 1000 Hz Gain 6 dB Q 1\n";
        let input: Vec<f32> = (0..9000)
            .map(|i| ((i * 13 % 29) as f32 - 14.0) / 40.0)
            .collect();
        let mut whole = input.clone();
        build(text, 1).process(&mut whole);
        let mut chunked = input.clone();
        let mut p = build(text, 1);
        for chunk in chunked.chunks_mut(333) {
            p.process(chunk);
        }
        assert_eq!(whole, chunked);
        assert_eq!(&whole[..3], &[0.0, 0.0, 0.0]);
    }

    #[test]
    fn filter_response_matches_measured_gain() {
        let steps = steps("Preamp: -2 dB\nFilter: ON PK Fc 1000 Hz Gain 6 dB Q 1\n", 2);
        let curves = response(&steps, 48_000, 2, &[1000.0, 20.0], &options()).unwrap();
        assert!((curves[0][0] - 4.0).abs() < 1e-6);
        assert!((curves[1][1] + 2.0).abs() < 0.1);
    }

    #[test]
    fn graphic_eq_and_loudness_run_with_latency() {
        let mut p = build("GraphicEQ: 20 6; 1000 6; 20000 6\n", 1);
        assert_eq!(p.latency_samples(), 128);
        let mut buf: Vec<f32> = (0..9600)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 0.25)
            .collect();
        p.process(&mut buf);
        let peak = buf[4800..].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!((peak - 0.5).abs() < 0.03, "peak {peak}");

        let steps = steps("LoudnessCorrection: Reference 83\n", 1);
        let quiet = BuildOptions {
            volume_db: -30.0,
            plugin_dir: Path::new("."),
        };
        let curves = response(&steps, 48_000, 1, &[50.0, 1000.0], &quiet).unwrap();
        assert!(curves[0][0] > 5.0 && curves[0][1].abs() < 0.1);
    }

    #[test]
    fn convolution_with_a_file_and_sample_rate_check() {
        let dir = tempfile::tempdir().unwrap();
        impulse::write_wav(&dir.path().join("half.wav"), 48_000, &[vec![0.5]]);
        impulse::write_wav(&dir.path().join("wrong.wav"), 44_100, &[vec![1.0]]);
        let ctx = Context {
            device: DeviceInfo::default(),
            sample_rate: 48_000,
            channels: 1,
            stage: Stage::PostMix,
        };
        let program = compile_text_plain(
            "Convolution: half.wav\nConvolution: wrong.wav\nConvolution: gone.wav\n",
            dir.path(),
            "t",
            &ctx,
        );
        let (mut p, diagnostics) = Pipeline::build(&program.steps, 48_000, 1, &options());
        assert_eq!(diagnostics.len(), 2);
        assert!(diagnostics[0].message.contains("44100"));
        let mut buf = vec![0.0f32; 600];
        buf[0] = 1.0;
        p.process(&mut buf);
        assert!((buf[128] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn unstable_filters_are_silenced_and_output_is_clamped() {
        let mut p = build("Preamp: 20 dB\n", 1);
        let mut buf = vec![0.5f32, f32::NAN, -0.5];
        p.process(&mut buf);
        assert_eq!(buf, vec![1.0, 0.0, -1.0]);
    }

    #[test]
    fn unrealisable_steps_are_skipped() {
        let s = steps(
            "Filter: ON PK Fc 30000 Hz Gain 3 dB Q 1\nPreamp: -6 dB\n",
            1,
        );
        let (p, d) = Pipeline::build(&s, 48_000, 1, &options());
        assert_eq!(d.len(), 1);
        assert!(!p.is_empty());
    }
}
