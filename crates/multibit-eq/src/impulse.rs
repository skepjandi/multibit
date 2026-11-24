//! Impulse response files for `Convolution:` (wav, flac, ogg/vorbis, aiff, caf).

use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

#[derive(Debug)]
pub struct Impulse {
    pub sample_rate: u32,
    /// One vector per channel.
    pub channels: Vec<Vec<f32>>,
}

pub fn load(path: &Path) -> Result<Impulse, String> {
    let file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("{} is not a supported audio file: {e}", path.display()))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or("the file has no audio track")?
        .clone();
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or("the file does not state its sample rate")?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &Default::default())
        .map_err(|e| format!("cannot decode {}: {e}", path.display()))?;

    let mut channels: Vec<Vec<f32>> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        if packet.track_id() != track.id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("cannot decode {}: {e}", path.display())),
        };
        let spec = *decoded.spec();
        let count = spec.channels.count();
        if channels.is_empty() {
            channels = vec![Vec::new(); count];
        }
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        for frame in buffer.samples().chunks_exact(count) {
            for (channel, sample) in channels.iter_mut().zip(frame) {
                channel.push(*sample);
            }
        }
    }
    if channels.is_empty() || channels[0].is_empty() {
        return Err(format!("{} contains no audio", path.display()));
    }
    Ok(Impulse {
        sample_rate,
        channels,
    })
}

#[cfg(test)]
pub(crate) fn write_wav(path: &Path, sample_rate: u32, channels: &[Vec<f32>]) {
    // 32-bit float WAV, written by hand to keep tests free of an encoder dependency.
    let frames = channels[0].len();
    let count = channels.len();
    let data_len = frames * count * 4;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * count as u32 * 4).to_le_bytes());
    out.extend_from_slice(&(count as u16 * 4).to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for i in 0..frames {
        for channel in channels {
            out.extend_from_slice(&channel[i].to_le_bytes());
        }
    }
    std::fs::write(path, out).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_stereo_wav() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ir.wav");
        write_wav(
            &path,
            44_100,
            &[vec![1.0, 0.5, 0.25], vec![0.0, -0.5, 0.125]],
        );
        let ir = load(&path).unwrap();
        assert_eq!(ir.sample_rate, 44_100);
        assert_eq!(
            ir.channels,
            vec![vec![1.0, 0.5, 0.25], vec![0.0, -0.5, 0.125]]
        );
    }

    #[test]
    fn reports_missing_and_non_audio_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(&dir.path().join("absent.wav"))
            .unwrap_err()
            .contains("cannot open"));
        let junk = dir.path().join("junk.wav");
        std::fs::write(&junk, b"not audio at all").unwrap();
        assert!(load(&junk).is_err());
    }
}
