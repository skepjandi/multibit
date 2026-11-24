# Equalizer

> System-wide parametric / graphic equalizer that reads the [Equalizer APO](https://sourceforge.net/projects/equalizerapo/) configuration language. Source: `crates/multibit-eq`, `crates/multibit-core/src/modules/eq.rs`, `crates/multibit-cli/src/eq.rs`.

Clean-room: written from the public configuration reference and user documentation of Equalizer APO (GPL-2.0). No Equalizer APO source was read or copied; MultiBit stays MIT.

## How it works (and how it differs from Equalizer APO)

Equalizer APO is a Windows Audio Processing Object loaded into the Windows audio engine. That mechanism exists on no other OS, and on Windows it needs a signed-driver exception and a reboot. MultiBit instead **relays** audio:

```
apps -> system output = loopback / virtual device -> [capture] -> filter chain -> [playback] -> real output device
```

`multibitd` captures from one device (the *input*, normally a loopback device that the system output is routed into), runs the compiled filter chain and plays the result on another device (the *output*). Both streams are opened with `cpal` (CoreAudio, WASAPI, ALSA). A small jitter buffer (`prefill_ms`, default 20 ms) sits between the two device clocks and is trimmed when the clocks drift (`stats.trims`); a buffer that runs dry is counted in `stats.underruns`.

Routing system audio into a loopback device is not something MultiBit can do for you; install one:

| OS | Loopback device |
|----|-----------------|
| macOS | BlackHole or similar: set it as the system output, select it as the equalizer input |
| Windows | VB-Cable or similar (Voicemeeter's virtual inputs work too) |
| Linux | `pactl load-module module-null-sink sink_name=multibit_eq`, set it as the output, select its monitor as the input |

The relay also works as a **microphone** effect: set `mode` to `capture`, the input to the microphone and the output to a virtual device that apps record from.

Consequences compared with Equalizer APO:

- Applications are not bypassed by exclusive-mode APIs only if the system output really is the loopback device; apps that open the real device directly (ASIO, WASAPI exclusive, hog mode) are not processed.
- Processing runs after the mix. The `Stage` command is supported (pre-mix and post-mix run one after the other on the same stream in `playback` mode, `capture` in `capture` mode), but there is no true per-application pre-mix stage.
- There is no Configurator, "original APO" chaining, protected-audio-path workaround, `EqualizerAPO.log` file or Voicemeeter plugin integration: they exist to manage the APO installation.
- Added latency: the jitter buffer, one convolution block (128, 256 or 512 frames depending on the filter length) for `GraphicEQ`, `Convolution` and `LoudnessCorrection`, the device buffers, and a plugin's reported delay.
- Output is clamped to full scale and non-finite samples become silence (an unstable `IIR` cannot blow up the speakers).

## Feature coverage

| Equalizer APO feature | Status |
|---|---|
| Virtually unlimited filters, any channel count | Yes; channel layouts with names for 1, 2, 4, 6 and 8 channels, numbers beyond |
| Low latency, low CPU | Biquads are sample-accurate with no added delay; FFT features add one block. `eq.benchmark` reports CPU and latency |
| `Preamp`, `Filter` (PK, Modal, PEQ, LP, LPQ, HP, HPQ, BP, LS, HS, LSC, HSC, LS/HS 6dB and 12dB, NO, AP, IIR) | Yes, see [Filter definitions](#filter-definitions) |
| `Delay` (ms or samples), `Copy` (factors, dB, constants, simultaneous assignment) | Yes |
| `GraphicEQ`, `Convolution` (wav, flac, ogg/vorbis, aiff, caf) | Yes; see below |
| `Include`, `Device`, `Channel`, `Stage` | Yes |
| Expressions: `Eval`, `If`/`ElseIf`/`Else`/`EndIf`, inline `` `expr` ``, variables, arrays, all listed operators, constants and functions | Yes (`readRegString` / `readRegDWORD` only on Windows) |
| Room EQ Wizard filter files (`Generic` and `FBQ2496` text export) | Read directly; `multibit eq import` copies them in |
| VST plugin support (`VSTPlugin`) | VST 2.4 only, audio only, no plugin editor window, in-process (a crashing plugin crashes the daemon). VST 3 is not supported |
| Loudness correction | `LoudnessCorrection` with MultiBit's own syntax (Equalizer APO's is undocumented); see below |
| Modular graphical editor with analysis plot | Equalizer page in the UI |
| Benchmark tool | `eq.benchmark` / `multibit eq benchmark` |
| Device selector, Configurator, Voicemeeter integration, troubleshooting options, log file | Not applicable: they manage the Windows APO installation |

## Configuration folder

`<data dir>/eq/config/` (macOS `~/Library/Application Support/multibit/eq/config`, Windows `%LOCALAPPDATA%\multibit\eq\config`, Linux `~/.local/share/multibit/eq/config`). On first start `config.txt` (`Preamp: 0 dB` and `Include: example.txt`) and `example.txt` are written. `config.txt` is the main file; relative `Include` and `Convolution` paths resolve against the file that names them. A second folder, `<data dir>/eq/VSTPlugins/`, is where relative `VSTPlugin` library paths are looked up.

The daemon recompiles the configuration twice a second while the equalizer runs. Saving any watched file (included files and impulse responses too) or a change in what an expression evaluates to swaps in a new filter chain without reopening the audio streams.

## Language

Lines are `Command: Parameters`. Lines that do not have that shape, comments (`#`) and unknown commands are ignored silently, as in the original. A command that is recognised but invalid is reported in `diagnostics` (file, line, message) and skipped; the rest of the configuration keeps running.

```
Device: Speakers; Benchmark
Preamp: -6 dB
Include: example.txt
Filter 1: ON PK Fc 50 Hz Gain -3.0 dB Q 10.00
Filter 2: ON PEQ Fc 100 Hz Gain 1.0 dB BW Oct 0.167
Channel: L
Preamp: -5 dB
Channel: 2 C
Filter: ON HP Fc 30 Hz
```

Scoping: variables are global. `Channel`, `Stage` and `Device` selections made inside an included file end with that file. An invalid `Channel` line selects no channel (commands after it do nothing) instead of silently keeping the previous selection.

`Device:` patterns match, case-insensitively and word by word, against `"<device name> <connection name> <guid>"`. MultiBit fills these with the **output** device's name, the audio host (`CoreAudio`, `WASAPI`, `ALSA`) and the device id, or the **input** device's in `capture` mode.

### Commands

| Command | Notes |
|---|---|
| `Preamp: <dB>` | Sums per channel |
| `Filter[ n]: ON\|OFF <type> ...` | `OFF` lines are skipped |
| `Delay: <t> ms` / `Delay: <n> samples` | Up to 10 s |
| `Copy: L=L+0.5*R R=-6dB*L+0.25` | All assignments read the values from before the command; a constant needs a decimal point (`L=2` is channel 2) |
| `GraphicEQ: 25 6; 40 4.5; ...` | Linear in log-frequency between bands, constant beyond the first and last band |
| `Convolution: file.wav` | The file's sample rate must equal the device rate (no resampling). Channels are assigned round-robin |
| `VSTPlugin: Library "path" [Thread true] [ChunkData "base64"] [Param value]...` | Parameters are matched by name (case-insensitive); `ChunkData` needs a plugin with program chunks. `Thread` is accepted but the plugin always runs on the audio thread. A `.vst` bundle path resolves to its binary. The library is native code chosen by the configuration, so treat configuration files like executables |
| `LoudnessCorrection: Reference <phon> [Attenuation <percent>]` | MultiBit syntax, see below |
| `Include: file` | Depth limit 16; loops are reported |
| `Device: a b; c` | `all` matches everything |
| `Channel: L R` / `Channel: 1 2` / `Channel: all` | Names: `L R C LFE RL RR SL SR`; 6 channels accept both `RL RR` and `SL SR` for positions 5 and 6 |
| `Stage: pre-mix post-mix capture` | Default is post-mix and capture. The `stage` constant is the stage being compiled |
| `Eval:`, `If:`, `ElseIf:`, `Else:`, `EndIf:` | Not allowed to guard `Device` lines |

### Expressions

Types: bool, int, float, string, matrix. Operators (low to high precedence): assignment (`= += -= *= /=`), `?:`, `or xor`, `and`, `|`, `&`, `== !=`, `< > <= >=`, `<< >>`, `+ - ||`, `* /`, unary `- + not`, `^` (right associative, binds tighter than unary minus), postfix `[i]`. `;` sequences expressions. `//` and `||` concatenate when one side is a string (so does `+`), `(float)` and `(int)` cast, `{a,b}` builds an array. Constants: `e pi inputChannelCount outputChannelCount sampleRate deviceName connectionName deviceGuid stage`. Functions: `abs sin cos tan sinh cosh tanh ln log log10 exp sqrt min max sum str2dbl strlen tolower toupper sizeof regexSearch regexReplace readRegString readRegDWORD`.

Choices where the public reference is silent: `log` is the natural logarithm (same as `ln`); `/` always produces a float and dividing by zero is an error; integral floats print without a decimal point when embedded in a line, so `Fc `sampleRate / 4` Hz` works; regular expressions use the Rust `regex` syntax (no look-around). The string-concatenation operator is not legible in the public page, so both `||` and `//` are accepted.

### Filter definitions

Second-order types are built from analog prototypes and the bilinear transform with frequency pre-warping (the audio-EQ-cookbook forms).

| Type | Response |
|---|---|
| `PK`, `PEQ`, `Modal` | Bell. `Modal` is the same bell; its `T60 target` is informational because Fc, Gain and Q already determine it |
| `LP`, `LPQ`, `HP`, `HPQ`, `BP`, `NO` | Q optional, default 0.7071. `BP` is a true band-pass with 0 dB peak |
| `AP` | All-pass, Q required |
| `LS`, `HS`, `LSC`, `HSC` | Second-order shelf with centre frequency; optional `Q`, or `LSC x dB` / `HSC x dB` slope. The slope form uses `1/Q² = 3.4798 (12/x - 1) + 2`, an empirical fit that reproduces both equivalences stated in the reference (`LSC 10.8 dB` gain 5 dB = `Q 0.6473`, `HSC 6 dB` gain -6 dB = `Q 0.4272`) |
| `LS 6dB`, `HS 6dB` | First-order shelf, corner at Fc (the pole) |
| `LS 12dB`, `HS 12dB` | Two cascaded 6 dB shelves of half the gain, corner at Fc |
| `IIR Order m Coefficients b0..bm a0..am` | Direct form II transposed, any order; `a0` is normalised |

Width can be `Q`, `BW Oct` (bandwidth in octaves). `Fc` must be above 0 and below half the sample rate, otherwise the filter is reported and skipped.

### GraphicEQ and convolution

`GraphicEQ` is realised as a **minimum-phase FIR** (cepstral design, 16384-point FFT, 8192 taps with a fade-out) run through a partitioned FFT convolver, so latency is one block (128 frames) instead of the half-length of a linear-phase filter. `Convolution` and `LoudnessCorrection` use the same convolver; the block grows to 256 / 512 frames for impulse responses longer than 16384 / 131072 samples.

### Loudness correction

Equalizer APO's loudness filter exists but its configuration syntax is not documented, so MultiBit defines its own: `LoudnessCorrection: Reference 83 Attenuation 100%`. It compensates for the ear's falling sensitivity at low levels using the ISO 226:2003 equal-loudness contours: the gain of each band is the difference between the contour (relative to 1 kHz) at the current level and at `Reference`, scaled by `Attenuation` (0 to 100%). The current level is `Reference + 20 log10(volume_percent / 100)` dB, where `volume_percent` is the equalizer setting (MultiBit does not read the system volume). Levels are clamped to 20-90 phon.

## Wire protocol

All methods are in the `eq.*` namespace; unknown ones return `unknown method: eq.<name>`.

| Method | Params | Result |
|---|---|---|
| `eq.status` | none | `{ enabled, running, error, settings_error, settings, config_dir, diagnostics, platform, format?, pipeline_latency_ms?, buffer_ms?, steps?, stats? }`. `format` and `stats` (`underruns`, `trims`, `load_percent`, `peaks_db` per channel since the last call) exist while running |
| `eq.devices` | none | `{ host, inputs: [{ id, name, is_default }], outputs: [...] }` |
| `eq.settings` | none | `{ enabled, input, output, mode, prefill_ms, volume_percent, config_file }` |
| `eq.set_settings` | any subset of the settings | status. `input` / `output` `null` = system default; validated before saving; restarts the relay when something changed |
| `eq.enable` | `{ enabled }` | status; error string when the devices cannot be opened (the preference stays on and `status.error` keeps the message) |
| `eq.config_files` | none | `{ dir, main, files: [{ file, size }] }` |
| `eq.config_read` | `{ file? }` | `{ file, text, items }` |
| `eq.config_write` | `{ file?, text }` or `{ file?, items }` | `{ file, diagnostics }`; applied immediately. Paths must be relative, inside the folder, without dot-prefixed parts; 1 MiB limit |
| `eq.config_delete` | `{ file }` | `null`; the main file cannot be deleted |
| `eq.parse` / `eq.render` | `{ text }` / `{ items }` | `{ items }` / `{ text }` |
| `eq.validate` | `{ text? \| file?, sample_rate?, channels?, device? }` | `{ ok, steps, diagnostics }`; builds the chain too, so missing impulse responses and bad plugins show up |
| `eq.response` | `{ text? \| file?, low?, high?, points?, sample_rate?, channels? }` | `{ sample_rate, frequencies, channels: [{ index, name, response_db }], peak_db, diagnostics }`. Magnitude per channel of preamps, filters, graphic EQ, loudness and convolution; `Copy` mixing, delays and plugins are not reflected |
| `eq.benchmark` | `{ text? \| file?, seconds?, sample_rate?, channels? }` | `{ init_ms, cpu_percent, realtime_factor, latency_ms, steps, diagnostics }` |
| `eq.catalog` | none | filter types, commands, channel layouts, stages, constants, functions |

`items` is the editor model: one object per line with a `kind` tag (`filter`, `preamp`, `graphic_eq`, `delay`, `copy`, `convolution`, `include`, `device`, `channel`, `stage`, `eval`, `if`, `else_if`, `else`, `end_if`, `vst`, `loudness`, `comment`, `raw`; field names in `crates/multibit-eq/src/model.rs`). Lines that are not well-formed commands stay `raw` and are written back untouched; recognised commands are written in canonical spacing. A command switched off in an editor is stored as a `#! ` comment.

## CLI

```bash
multibit eq status | enable | disable | devices
multibit eq set --input "BlackHole 2ch" --output "MacBook Pro Speakers" --prefill-ms 20
multibit eq files | show [file] | write [--file f] (--from path | --text t | stdin) | delete f
multibit eq import ~/Downloads/rew-filters.txt        # then add "Include: rew-filters.txt" to config.txt
multibit eq validate --file config.txt
multibit eq response --text "Filter: ON PK Fc 1000 Hz Gain 6 dB Q 1" --points 16
multibit eq benchmark --file config.txt --seconds 3
multibit eq catalog
```

`--input default` selects the system default device.

## Verified / Not verified

**Verified (automated):** expression language (reference examples), every filter type against its analytic response and in the time domain, the two documented `LSC`/`HSC` Q equivalences, configuration compiler (reference example, control flow, stages, includes, devices, copy, error reporting), min-phase FIR magnitude, ISO 226 contour values, partitioned convolver against direct convolution, impulse-response loading, pipeline chunking independence, VST 2 hosting against a plugin compiled in the test (parameters by name, chunk, latency), relay jitter-buffer logic, the `eq.*` service with a fake audio backend (reload on save and on disk edit), editor model round trip, CLI request shapes. `cargo clippy -D warnings` clean; the crate type-checks for `x86_64-pc-windows-msvc`.

**Verified (manual, macOS 26):** daemon and CLI end to end in a throwaway `$HOME`; the relay opened the real microphone and speakers through CoreAudio with a silent configuration and reported format, latency and meters.

**Not verified:** listening to the processed output, a real loopback device, Windows and Linux at runtime (including the ALSA build), WASAPI and ALSA stream behaviour, long-run clock drift, VST plugins other than the test plugin (no VST3, no editors), the Windows registry functions, the `eq.*` UI on any OS beyond what its own section reports.

## See also

[Daemon Protocol](./daemon-protocol.md), [Platform Support](./platform-support.md), [UI](./ui.md).
