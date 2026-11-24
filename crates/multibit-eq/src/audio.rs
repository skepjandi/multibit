//! Audio I/O: capture from one device, run the [`Pipeline`], play to another.
//!
//! System-wide use means routing the system output into a virtual loopback device and letting
//! this relay read it (see `docs/wiki/equalizer.md`). The relay keeps a small jitter buffer
//! between the two device clocks and trims it when the clocks drift.

use crate::pipeline::Pipeline;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Device, SampleFormat, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapRb};
use serde::Serialize;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

const MAX_PEAK_CHANNELS: usize = 8;
/// Frames rendered per pass of the relay; callbacks larger than this are split.
const RENDER_FRAMES: usize = 4096;

#[derive(Debug, Clone, Serialize)]
pub struct DeviceEntry {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceList {
    pub host: String,
    pub inputs: Vec<DeviceEntry>,
    pub outputs: Vec<DeviceEntry>,
}

fn entry(device: &Device, default_id: Option<&str>) -> Option<DeviceEntry> {
    let id = device.id().ok()?.to_string();
    let name = device.description().ok()?.name().to_string();
    Some(DeviceEntry {
        is_default: default_id == Some(id.as_str()),
        id,
        name,
    })
}

pub fn list_devices() -> DeviceList {
    let host = cpal::default_host();
    let default_in = host
        .default_input_device()
        .and_then(|d| d.id().ok())
        .map(|i| i.to_string());
    let default_out = host
        .default_output_device()
        .and_then(|d| d.id().ok())
        .map(|i| i.to_string());
    let inputs = host
        .input_devices()
        .map(|it| {
            it.filter_map(|d| entry(&d, default_in.as_deref()))
                .collect()
        })
        .unwrap_or_default();
    let outputs = host
        .output_devices()
        .map(|it| {
            it.filter_map(|d| entry(&d, default_out.as_deref()))
                .collect()
        })
        .unwrap_or_default();
    DeviceList {
        host: host.id().to_string(),
        inputs,
        outputs,
    }
}

fn find(host: &cpal::Host, id: Option<&str>, input: bool) -> Result<Device, String> {
    let kind = if input { "input" } else { "output" };
    let Some(id) = id else {
        return if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        }
        .ok_or_else(|| format!("no default {kind} device"));
    };
    if let Ok(parsed) = id.parse() {
        if let Some(device) = host.device_by_id(&parsed) {
            return Ok(device);
        }
    }
    let mut devices: Vec<Device> = if input {
        host.input_devices().map_err(|e| e.to_string())?.collect()
    } else {
        host.output_devices().map_err(|e| e.to_string())?.collect()
    };
    devices.retain(|d| d.description().is_ok_and(|n| n.name() == id));
    devices
        .into_iter()
        .next()
        .ok_or_else(|| format!("{kind} device '{id}' not found"))
}

#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// `None`: the system default device.
    pub input: Option<String>,
    pub output: Option<String>,
    pub prefill_ms: u32,
}

/// The resolved devices and the format both streams will use.
#[derive(Debug, Clone, Serialize)]
pub struct Format {
    pub host: String,
    pub input_id: String,
    pub input_name: String,
    pub output_id: String,
    pub output_name: String,
    pub sample_rate: u32,
    pub in_channels: usize,
    pub out_channels: usize,
}

struct Resolved {
    input: Device,
    output: Device,
    format: Format,
    in_format: SampleFormat,
    out_format: SampleFormat,
}

fn resolve(selection: &Selection) -> Result<Resolved, String> {
    let host = cpal::default_host();
    let input = find(&host, selection.input.as_deref(), true)?;
    let output = find(&host, selection.output.as_deref(), false)?;
    let describe = |d: &Device| -> Result<(String, String), String> {
        Ok((
            d.id().map_err(|e| e.to_string())?.to_string(),
            d.description()
                .map_err(|e| e.to_string())?
                .name()
                .to_string(),
        ))
    };
    let (input_id, input_name) = describe(&input)?;
    let (output_id, output_name) = describe(&output)?;
    if input_id == output_id {
        return Err("input and output are the same device; that would feed back".into());
    }
    let in_cfg = input
        .default_input_config()
        .map_err(|e| format!("{input_name}: {e}"))?;
    let out_cfg = output
        .default_output_config()
        .map_err(|e| format!("{output_name}: {e}"))?;
    let sample_rate = in_cfg.sample_rate();
    let supports = output
        .supported_output_configs()
        .map_err(|e| e.to_string())?
        .any(|r| r.min_sample_rate() <= sample_rate && sample_rate <= r.max_sample_rate());
    if !supports {
        return Err(format!(
            "{output_name} does not run at {sample_rate} Hz, the rate of {input_name}; set both devices to the same rate"
        ));
    }
    Ok(Resolved {
        format: Format {
            host: host.id().to_string(),
            input_id,
            input_name,
            output_id,
            output_name,
            sample_rate,
            in_channels: usize::from(in_cfg.channels()),
            out_channels: usize::from(out_cfg.channels()),
        },
        in_format: in_cfg.sample_format(),
        out_format: out_cfg.sample_format(),
        input,
        output,
    })
}

pub fn probe(selection: &Selection) -> Result<Format, String> {
    resolve(selection).map(|r| r.format)
}

/// Counters the audio threads publish and the service reads.
#[derive(Default)]
pub struct Stats {
    pub underruns: AtomicU64,
    pub trims: AtomicU64,
    /// Output processing time as a share of the buffer duration, in permille.
    pub load_permille: AtomicU32,
    peaks: [AtomicU32; MAX_PEAK_CHANNELS],
}

impl Stats {
    fn note_peak(&self, channel: usize, value: f32) {
        if let Some(slot) = self.peaks.get(channel) {
            if value > f32::from_bits(slot.load(Ordering::Relaxed)) {
                slot.store(value.to_bits(), Ordering::Relaxed);
            }
        }
    }

    /// Peak per channel since the last call.
    pub fn take_peaks(&self, channels: usize) -> Vec<f32> {
        self.peaks
            .iter()
            .take(channels.min(MAX_PEAK_CHANNELS))
            .map(|p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
            .collect()
    }
}

/// Everything the output callback does, independent of any audio device.
pub struct Relay {
    consumer: HeapCons<f32>,
    pipeline: Arc<Mutex<Pipeline>>,
    stats: Arc<Stats>,
    in_channels: usize,
    out_channels: usize,
    target_frames: usize,
    primed: bool,
    scratch: Vec<f32>,
    sample_rate: u32,
}

impl Relay {
    pub fn new(
        consumer: HeapCons<f32>,
        pipeline: Arc<Mutex<Pipeline>>,
        stats: Arc<Stats>,
        format: &Format,
        prefill_ms: u32,
    ) -> Self {
        let target_frames = (format.sample_rate as usize * prefill_ms as usize / 1000).max(64);
        Self {
            consumer,
            pipeline,
            stats,
            in_channels: format.in_channels,
            out_channels: format.out_channels,
            target_frames,
            primed: false,
            scratch: vec![0.0; RENDER_FRAMES * format.in_channels],
            sample_rate: format.sample_rate,
        }
    }

    /// Fill interleaved `out` (device channel layout) with processed audio.
    pub fn render(&mut self, out: &mut [f32]) {
        let started = Instant::now();
        let frames_total = out.len() / self.out_channels.max(1);
        for chunk in out.chunks_mut(RENDER_FRAMES * self.out_channels) {
            self.render_chunk(chunk);
        }
        if frames_total > 0 {
            let budget = frames_total as f64 / f64::from(self.sample_rate);
            let load = (started.elapsed().as_secs_f64() / budget * 1000.0) as u32;
            self.stats.load_permille.store(load, Ordering::Relaxed);
        }
    }

    fn render_chunk(&mut self, out: &mut [f32]) {
        let (ic, oc) = (self.in_channels, self.out_channels);
        let frames = out.len() / oc;
        let wanted = frames * ic;
        let available = self.consumer.occupied_len();
        if !self.primed {
            if available >= self.target_frames * ic + wanted {
                self.primed = true;
            } else {
                out.fill(0.0);
                return;
            }
        } else if available < wanted {
            self.stats.underruns.fetch_add(1, Ordering::Relaxed);
            self.primed = false;
            out.fill(0.0);
            return;
        }
        let block = &mut self.scratch[..wanted];
        self.consumer.pop_slice(block);
        if let Ok(mut pipeline) = self.pipeline.try_lock() {
            pipeline.process(block);
        }
        for (frame_in, frame_out) in block.chunks_exact(ic).zip(out.chunks_exact_mut(oc)) {
            map_channels(frame_in, frame_out);
        }
        let mut peaks = [0.0f32; MAX_PEAK_CHANNELS];
        for frame in block.chunks_exact(ic) {
            for (peak, sample) in peaks.iter_mut().zip(frame) {
                *peak = peak.max(sample.abs());
            }
        }
        for (c, peak) in peaks.iter().take(ic).enumerate() {
            self.stats.note_peak(c, *peak);
        }
        // Clock drift: keep the buffer near its target.
        let surplus = self
            .consumer
            .occupied_len()
            .saturating_sub(self.target_frames * ic * 3);
        if surplus > 0 {
            self.consumer.skip(surplus - surplus % ic);
            self.stats.trims.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Maps one frame between channel counts: extra output channels are silent, a mono source feeds
/// every output, and a mono output receives the mean.
fn map_channels(input: &[f32], output: &mut [f32]) {
    match (input.len(), output.len()) {
        (i, o) if i == o => output.copy_from_slice(input),
        (1, _) => output.fill(input[0]),
        (_, 1) => output[0] = input.iter().sum::<f32>() / input.len() as f32,
        (i, o) => {
            let n = i.min(o);
            output[..n].copy_from_slice(&input[..n]);
            output[n..].fill(0.0);
        }
    }
}

pub struct AudioEngine {
    pub format: Format,
    pub stats: Arc<Stats>,
    pipeline: Arc<Mutex<Pipeline>>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl AudioEngine {
    /// Opens both devices and starts relaying. `build` receives the resolved format and returns
    /// the pipeline to run, so the configuration is compiled for the real rate and channel count.
    pub fn start(
        selection: &Selection,
        build: impl FnOnce(&Format) -> Pipeline + Send + 'static,
    ) -> Result<Self, String> {
        let selection = selection.clone();
        let stats = Arc::new(Stats::default());
        let (ready_tx, ready_rx) =
            mpsc::channel::<Result<(Format, Arc<Mutex<Pipeline>>), String>>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread_stats = Arc::clone(&stats);
        // cpal streams are not Send on every platform, so one thread creates and owns them.
        let thread = thread::Builder::new()
            .name("multibit-eq-audio".into())
            .spawn(move || {
                let streams = open(&selection, build, thread_stats);
                match streams {
                    Ok(open) => {
                        let _ =
                            ready_tx.send(Ok((open.format.clone(), Arc::clone(&open.pipeline))));
                        let _ = stop_rx.recv();
                        drop(open);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        match ready_rx
            .recv()
            .map_err(|_| "the audio thread exited".to_string())?
        {
            Ok((format, pipeline)) => Ok(Self {
                format,
                stats,
                pipeline,
                stop: Some(stop_tx),
                thread: Some(thread),
            }),
            Err(e) => {
                let _ = thread.join();
                Err(e)
            }
        }
    }

    /// Replace the running chain (configuration reload). The audio thread never waits for it.
    pub fn swap_pipeline(&self, next: Pipeline) {
        if let Ok(mut guard) = self.pipeline.lock() {
            *guard = next;
        }
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Open {
    format: Format,
    pipeline: Arc<Mutex<Pipeline>>,
    _input: cpal::Stream,
    _output: cpal::Stream,
}

fn open(
    selection: &Selection,
    build: impl FnOnce(&Format) -> Pipeline,
    stats: Arc<Stats>,
) -> Result<Open, String> {
    let resolved = resolve(selection)?;
    let format = resolved.format.clone();
    let pipeline = Arc::new(Mutex::new(build(&format)));
    let prefill = if selection.prefill_ms == 0 {
        20
    } else {
        selection.prefill_ms
    };
    let capacity = (format.sample_rate as usize * format.in_channels * 500 / 1000).max(8192);
    let (producer, consumer) = HeapRb::<f32>::new(capacity).split();
    let relay = Relay::new(consumer, Arc::clone(&pipeline), stats, &format, prefill);

    let input_cfg = StreamConfig {
        channels: format.in_channels as u16,
        sample_rate: format.sample_rate,
        buffer_size: BufferSize::Default,
    };
    let output_cfg = StreamConfig {
        channels: format.out_channels as u16,
        sample_rate: format.sample_rate,
        buffer_size: BufferSize::Default,
    };
    let input = build_input(&resolved.input, input_cfg, resolved.in_format, producer)?;
    let output = build_output(&resolved.output, output_cfg, resolved.out_format, relay)?;
    input
        .play()
        .map_err(|e| format!("cannot start capture: {e}"))?;
    output
        .play()
        .map_err(|e| format!("cannot start playback: {e}"))?;
    Ok(Open {
        format,
        pipeline,
        _input: input,
        _output: output,
    })
}

fn log_error(error: cpal::Error) {
    eprintln!("multibitd: equalizer audio stream: {error}");
}

fn build_input(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    mut producer: ringbuf::HeapProd<f32>,
) -> Result<cpal::Stream, String> {
    let mut convert: Vec<f32> = Vec::new();
    macro_rules! stream {
        ($t:ty) => {
            device.build_input_stream(
                config,
                move |data: &[$t], _| {
                    convert.clear();
                    convert.extend(data.iter().map(|s| cpal::Sample::to_sample::<f32>(*s)));
                    producer.push_slice(&convert);
                },
                log_error,
                None,
            )
        };
    }
    match format {
        SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _| {
                producer.push_slice(data);
            },
            log_error,
            None,
        ),
        SampleFormat::I16 => stream!(i16),
        SampleFormat::I32 => stream!(i32),
        SampleFormat::U16 => stream!(u16),
        other => return Err(format!("unsupported input sample format {other}")),
    }
    .map_err(|e| format!("cannot open the input device: {e}"))
}

fn build_output(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    mut relay: Relay,
) -> Result<cpal::Stream, String> {
    let mut convert: Vec<f32> = Vec::new();
    macro_rules! stream {
        ($t:ty) => {
            device.build_output_stream(
                config,
                move |data: &mut [$t], _| {
                    convert.resize(data.len(), 0.0);
                    relay.render(&mut convert);
                    for (out, sample) in data.iter_mut().zip(&convert) {
                        *out = cpal::Sample::from_sample::<f32>(*sample);
                    }
                },
                log_error,
                None,
            )
        };
    }
    match format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _| relay.render(data),
            log_error,
            None,
        ),
        SampleFormat::I16 => stream!(i16),
        SampleFormat::I32 => stream!(i32),
        SampleFormat::U16 => stream!(u16),
        other => return Err(format!("unsupported output sample format {other}")),
    }
    .map_err(|e| format!("cannot open the output device: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::BuildOptions;
    use crate::script::{compile_text_plain, Context, DeviceInfo, Stage};
    use std::path::Path;

    fn format(ic: usize, oc: usize) -> Format {
        Format {
            host: "test".into(),
            input_id: "i".into(),
            input_name: "i".into(),
            output_id: "o".into(),
            output_name: "o".into(),
            sample_rate: 48_000,
            in_channels: ic,
            out_channels: oc,
        }
    }

    fn pipeline(text: &str, channels: usize) -> Arc<Mutex<Pipeline>> {
        let ctx = Context {
            device: DeviceInfo::default(),
            sample_rate: 48_000,
            channels,
            stage: Stage::PostMix,
        };
        let program = compile_text_plain(text, Path::new("."), "t", &ctx);
        let options = BuildOptions {
            volume_db: 0.0,
            plugin_dir: Path::new("."),
        };
        Arc::new(Mutex::new(
            Pipeline::build(&program.steps, 48_000, channels, &options).0,
        ))
    }

    fn relay(text: &str, ic: usize, oc: usize) -> (Relay, ringbuf::HeapProd<f32>, Arc<Stats>) {
        let (producer, consumer) = HeapRb::<f32>::new(48_000 * ic).split();
        let stats = Arc::new(Stats::default());
        let relay = Relay::new(
            consumer,
            pipeline(text, ic),
            Arc::clone(&stats),
            &format(ic, oc),
            10,
        );
        (relay, producer, stats)
    }

    #[test]
    fn waits_for_the_jitter_buffer_then_relays_processed_audio() {
        let (mut relay, mut producer, stats) = relay("Preamp: -6.0206 dB\n", 2, 2);
        let mut out = vec![1.0f32; 64];
        relay.render(&mut out);
        assert!(out.iter().all(|s| *s == 0.0), "silence until primed");

        producer.push_slice(&vec![0.8f32; 2 * 600]);
        let mut out = vec![1.0f32; 64];
        relay.render(&mut out);
        assert!(out.iter().all(|s| (s - 0.4).abs() < 1e-3));
        assert!(
            (stats.take_peaks(2)[0] - 0.4).abs() < 1e-3,
            "peak is measured after processing"
        );
        assert_eq!(stats.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn underrun_is_counted_and_playback_resumes_after_refilling() {
        let (mut relay, mut producer, stats) = relay("", 1, 1);
        producer.push_slice(&vec![0.5f32; 600]);
        let mut out = vec![0.0f32; 64];
        relay.render(&mut out);
        // Drain until the buffer runs dry.
        for _ in 0..20 {
            relay.render(&mut out);
        }
        assert!(stats.underruns.load(Ordering::Relaxed) >= 1);
        assert!(out.iter().all(|s| *s == 0.0));
        producer.push_slice(&vec![0.5f32; 600]);
        relay.render(&mut out);
        assert!(out.iter().all(|s| *s == 0.5));
    }

    #[test]
    fn surplus_from_a_fast_input_clock_is_trimmed() {
        let (mut relay, mut producer, stats) = relay("", 1, 1);
        producer.push_slice(&vec![0.1f32; 20_000]);
        let mut out = vec![0.0f32; 64];
        relay.render(&mut out);
        assert!(stats.trims.load(Ordering::Relaxed) >= 1);
        assert!(relay.consumer.occupied_len() <= 480 * 3);
    }

    #[test]
    fn channel_counts_are_adapted() {
        let mut out = [9.0; 4];
        map_channels(&[0.5], &mut out);
        assert_eq!(out, [0.5; 4]);
        let mut out = [9.0; 1];
        map_channels(&[0.2, 0.4], &mut out);
        assert!((out[0] - 0.3).abs() < 1e-6);
        let mut out = [9.0; 4];
        map_channels(&[0.1, 0.2], &mut out);
        assert_eq!(out, [0.1, 0.2, 0.0, 0.0]);
        let mut out = [9.0; 2];
        map_channels(&[0.1, 0.2, 0.3], &mut out);
        assert_eq!(out, [0.1, 0.2]);
    }

    #[test]
    fn device_enumeration_never_panics() {
        let list = list_devices();
        assert!(!list.host.is_empty());
    }
}
