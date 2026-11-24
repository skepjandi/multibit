//! VST 2.4 plugin hosting for `VSTPlugin:`. Audio only; no editor windows and no MIDI.
//!
//! A plugin runs inside the daemon process: a plugin that crashes takes the daemon down, the
//! same trade-off as loading it into any host without sandboxing.

use crate::script::VstSpec;
use libloading::Library;
use std::ffi::{c_char, c_void, CStr};
use std::path::{Path, PathBuf};

const MAGIC: i32 = 0x5673_7450; // 'VstP'
const EFF_OPEN: i32 = 0;
const EFF_CLOSE: i32 = 1;
const EFF_GET_PARAM_NAME: i32 = 8;
const EFF_SET_SAMPLE_RATE: i32 = 10;
const EFF_SET_BLOCK_SIZE: i32 = 11;
const EFF_MAINS_CHANGED: i32 = 12;
const EFF_SET_CHUNK: i32 = 24;
const EFF_START_PROCESS: i32 = 71;
const FLAG_CAN_REPLACING: i32 = 1 << 4;
const FLAG_PROGRAM_CHUNKS: i32 = 1 << 5;

type Dispatcher = unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type Process = unsafe extern "C" fn(*mut AEffect, *mut *mut f32, *mut *mut f32, i32);
type SetParameter = unsafe extern "C" fn(*mut AEffect, i32, f32);
type GetParameter = unsafe extern "C" fn(*mut AEffect, i32) -> f32;
type HostCallback = unsafe extern "C" fn(*mut AEffect, i32, i32, isize, *mut c_void, f32) -> isize;
type EntryPoint = unsafe extern "C" fn(HostCallback) -> *mut AEffect;

#[repr(C)]
struct AEffect {
    magic: i32,
    dispatcher: Dispatcher,
    process: Process,
    set_parameter: SetParameter,
    get_parameter: GetParameter,
    num_programs: i32,
    num_params: i32,
    num_inputs: i32,
    num_outputs: i32,
    flags: i32,
    reserved1: isize,
    reserved2: isize,
    initial_delay: i32,
    real_qualities: i32,
    off_qualities: i32,
    io_ratio: f32,
    object: *mut c_void,
    user: *mut c_void,
    unique_id: i32,
    version: i32,
    process_replacing: Process,
    process_double_replacing: *mut c_void,
    future: [u8; 56],
}

const MAX_BLOCK: usize = 4096;

pub struct VstInstance {
    effect: *mut AEffect,
    inputs: Vec<Vec<f32>>,
    outputs: Vec<Vec<f32>>,
    sample_rate: f32,
    // Declared last: the library must outlive every call into the plugin.
    _library: Library,
}

// The instance is moved to the audio thread and used from there only.
unsafe impl Send for VstInstance {}

unsafe extern "C" fn host_callback(
    _effect: *mut AEffect,
    opcode: i32,
    _index: i32,
    _value: isize,
    ptr: *mut c_void,
    _opt: f32,
) -> isize {
    const MASTER_VERSION: i32 = 1;
    const MASTER_VENDOR_STRING: i32 = 32;
    const MASTER_PRODUCT_STRING: i32 = 33;
    const MASTER_VENDOR_VERSION: i32 = 34;
    const MASTER_LANGUAGE: i32 = 38;
    let write = |text: &str| {
        if !ptr.is_null() {
            let bytes = text.as_bytes();
            // Hosts hand out at least 64 bytes for these strings (kVstMaxVendorStrLen is 64).
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
                *ptr.cast::<u8>().add(bytes.len()) = 0;
            }
        }
        1
    };
    match opcode {
        MASTER_VERSION => 2400,
        MASTER_VENDOR_STRING => write("MultiBit"),
        MASTER_PRODUCT_STRING => write("MultiBit EQ"),
        MASTER_VENDOR_VERSION => 1,
        MASTER_LANGUAGE => 1,
        _ => 0,
    }
}

/// `.vst` and `.component`-style bundles keep the binary in `Contents/MacOS`.
fn binary_path(path: &Path) -> Result<PathBuf, String> {
    if !path.is_dir() {
        return Ok(path.to_path_buf());
    }
    let macos = path.join("Contents/MacOS");
    std::fs::read_dir(&macos)
        .map_err(|e| format!("{} has no Contents/MacOS: {e}", path.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_file())
        .ok_or_else(|| format!("{} contains no plugin binary", path.display()))
}

impl VstInstance {
    /// `search` is where relative library paths are looked up.
    pub fn load(spec: &VstSpec, search: &Path, sample_rate: f64) -> Result<Self, String> {
        let requested = Path::new(&spec.library);
        let path = if requested.is_absolute() {
            requested.to_path_buf()
        } else {
            search.join(requested)
        };
        let binary = binary_path(&path)?;
        // SAFETY: loading a plugin runs its initialisers; that is the point of a plugin host.
        let library = unsafe { Library::new(&binary) }
            .map_err(|e| format!("cannot load {}: {e}", binary.display()))?;
        let entry: EntryPoint = unsafe {
            let symbol = library
                .get::<EntryPoint>(b"VSTPluginMain\0")
                .or_else(|_| library.get::<EntryPoint>(b"main_macho\0"))
                .or_else(|_| library.get::<EntryPoint>(b"main\0"))
                .map_err(|_| {
                    format!(
                        "{} is not a VST 2 plugin (no VSTPluginMain); VST 3 is not supported",
                        binary.display()
                    )
                })?;
            *symbol
        };
        // SAFETY: the plugin returns a heap object it owns until effClose.
        let effect = unsafe { entry(host_callback) };
        if effect.is_null() || unsafe { (*effect).magic } != MAGIC {
            return Err(format!(
                "{} did not return a VST 2 effect",
                binary.display()
            ));
        }
        let (inputs, outputs, flags) = unsafe {
            (
                (*effect).num_inputs.max(0) as usize,
                (*effect).num_outputs.max(0) as usize,
                (*effect).flags,
            )
        };
        if flags & FLAG_CAN_REPLACING == 0 {
            return Err("the plugin does not support processReplacing".into());
        }
        let mut instance = Self {
            effect,
            inputs: vec![vec![0.0; MAX_BLOCK]; inputs],
            outputs: vec![vec![0.0; MAX_BLOCK]; outputs],
            sample_rate: sample_rate as f32,
            _library: library,
        };
        instance.start();
        instance.restore(spec)?;
        Ok(instance)
    }

    fn dispatch(&self, opcode: i32, index: i32, value: isize, ptr: *mut c_void, opt: f32) -> isize {
        // SAFETY: `effect` is valid until `Drop`.
        unsafe { ((*self.effect).dispatcher)(self.effect, opcode, index, value, ptr, opt) }
    }

    fn start(&mut self) {
        self.dispatch(EFF_OPEN, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(
            EFF_SET_SAMPLE_RATE,
            0,
            0,
            std::ptr::null_mut(),
            self.sample_rate,
        );
        self.dispatch(
            EFF_SET_BLOCK_SIZE,
            0,
            MAX_BLOCK as isize,
            std::ptr::null_mut(),
            0.0,
        );
        self.dispatch(EFF_MAINS_CHANGED, 0, 1, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_START_PROCESS, 0, 0, std::ptr::null_mut(), 0.0);
    }

    fn restore(&mut self, spec: &VstSpec) -> Result<(), String> {
        // SAFETY: `effect` is valid.
        let (flags, count) = unsafe { ((*self.effect).flags, (*self.effect).num_params) };
        if let Some(chunk) = &spec.chunk {
            if flags & FLAG_PROGRAM_CHUNKS == 0 {
                return Err("the plugin does not accept ChunkData".into());
            }
            self.dispatch(
                EFF_SET_CHUNK,
                0,
                chunk.len() as isize,
                chunk.as_ptr().cast_mut().cast(),
                0.0,
            );
        }
        for (name, value) in &spec.params {
            let index = (0..count)
                .find(|i| self.parameter_name(*i).eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("the plugin has no parameter '{name}'"))?;
            // SAFETY: `index` is within the plugin's parameter count.
            unsafe { ((*self.effect).set_parameter)(self.effect, index, *value as f32) };
        }
        Ok(())
    }

    fn parameter_name(&self, index: i32) -> String {
        let mut buffer = [0 as c_char; 64];
        self.dispatch(
            EFF_GET_PARAM_NAME,
            index,
            0,
            buffer.as_mut_ptr().cast(),
            0.0,
        );
        // SAFETY: the buffer was zero-initialised and the plugin writes a C string into it.
        unsafe { CStr::from_ptr(buffer.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn latency(&self) -> usize {
        // SAFETY: `effect` is valid.
        unsafe { (*self.effect).initial_delay.max(0) as usize }
    }

    /// Processes the selected channels in place. Plugin input `i` receives `channels[i]`;
    /// channels beyond the plugin's inputs or outputs pass through untouched.
    pub fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len()).min(MAX_BLOCK);
        if frames == 0 {
            return;
        }
        for (input, channel) in self.inputs.iter_mut().zip(channels.iter()) {
            input[..frames].copy_from_slice(&channel[..frames]);
        }
        for input in self.inputs.iter_mut().skip(channels.len()) {
            input[..frames].fill(0.0);
        }
        let mut in_ptrs: Vec<*mut f32> = self.inputs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        let mut out_ptrs: Vec<*mut f32> = self.outputs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        // SAFETY: the pointer arrays match numInputs/numOutputs and every buffer holds MAX_BLOCK.
        unsafe {
            ((*self.effect).process_replacing)(
                self.effect,
                in_ptrs.as_mut_ptr(),
                out_ptrs.as_mut_ptr(),
                frames as i32,
            );
        }
        for (channel, output) in channels.iter_mut().zip(self.outputs.iter()) {
            channel[..frames].copy_from_slice(&output[..frames]);
        }
    }
}

impl Drop for VstInstance {
    fn drop(&mut self) {
        self.dispatch(EFF_MAINS_CHANGED, 0, 0, std::ptr::null_mut(), 0.0);
        self.dispatch(EFF_CLOSE, 0, 0, std::ptr::null_mut(), 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const PLUGIN: &str = r#"
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
typedef struct AEffect AEffect;
typedef intptr_t (*Dispatcher)(AEffect*, int32_t, int32_t, intptr_t, void*, float);
typedef void (*Process)(AEffect*, float**, float**, int32_t);
typedef void (*SetParam)(AEffect*, int32_t, float);
typedef float (*GetParam)(AEffect*, int32_t);
struct AEffect {
  int32_t magic; Dispatcher dispatcher; Process process; SetParam setParameter; GetParam getParameter;
  int32_t numPrograms, numParams, numInputs, numOutputs, flags;
  intptr_t resvd1, resvd2; int32_t initialDelay, realQualities, offQualities; float ioRatio;
  void* object; void* user; int32_t uniqueID, version; Process processReplacing; void* processDouble;
  char future[56];
};
static float gain = 1.0f;
static intptr_t dispatch(AEffect* e, int32_t op, int32_t i, intptr_t v, void* p, float o) {
  if (op == 8) { strcpy((char*)p, "Gain"); }
  if (op == 24) { gain = *(float*)p; }
  return 0;
}
static void process(AEffect* e, float** in, float** out, int32_t n) {
  for (int c = 0; c < 2; c++) for (int i = 0; i < n; i++) out[c][i] = in[c][i] * gain;
}
static void setp(AEffect* e, int32_t i, float v) { gain = v; }
static float getp(AEffect* e, int32_t i) { return gain; }
typedef intptr_t (*Host)(AEffect*, int32_t, int32_t, intptr_t, void*, float);
AEffect* VSTPluginMain(Host host) {
  AEffect* e = calloc(1, sizeof(AEffect));
  e->magic = 0x56737450; e->dispatcher = dispatch; e->process = (Process)process;
  e->setParameter = setp; e->getParameter = getp; e->numParams = 1;
  e->numInputs = 2; e->numOutputs = 2; e->flags = (1 << 4) | (1 << 5);
  e->processReplacing = process; e->initialDelay = 7;
  return e;
}
"#;

    fn build_plugin(dir: &Path) -> Option<PathBuf> {
        let source = dir.join("plugin.c");
        std::fs::write(&source, PLUGIN).ok()?;
        let library = dir.join(if cfg!(target_os = "macos") {
            "plugin.dylib"
        } else {
            "plugin.so"
        });
        let status = Command::new("cc")
            .args(["-shared", "-fPIC", "-o"])
            .arg(&library)
            .arg(&source)
            .status()
            .ok()?;
        status.success().then_some(library)
    }

    fn spec(library: &Path, params: Vec<(String, f64)>, chunk: Option<Vec<u8>>) -> VstSpec {
        VstSpec {
            library: library.display().to_string(),
            thread: false,
            chunk,
            params,
        }
    }

    #[test]
    #[cfg(unix)]
    fn hosts_a_vst2_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let Some(library) = build_plugin(dir.path()) else {
            eprintln!("no C compiler available; skipping");
            return;
        };
        let mut plugin = VstInstance::load(
            &spec(&library, vec![("gain".into(), 0.5)], None),
            dir.path(),
            48_000.0,
        )
        .unwrap();
        assert_eq!(plugin.latency(), 7);
        let mut left = vec![1.0f32, -1.0, 0.5];
        let mut right = vec![0.2f32, 0.4, 0.6];
        plugin.process(&mut [&mut left, &mut right]);
        assert_eq!(left, vec![0.5, -0.5, 0.25]);
        assert_eq!(right, vec![0.1, 0.2, 0.3]);

        let chunk = 0.25f32.to_ne_bytes().to_vec();
        let mut plugin =
            VstInstance::load(&spec(&library, vec![], Some(chunk)), dir.path(), 48_000.0).unwrap();
        let mut mono = vec![1.0f32, 2.0];
        plugin.process(&mut [&mut mono]);
        assert_eq!(mono, vec![0.25, 0.5]);
    }

    #[test]
    fn reports_unusable_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let missing = VstInstance::load(
            &spec(&dir.path().join("none.dll"), vec![], None),
            dir.path(),
            48_000.0,
        );
        assert!(missing.err().unwrap().contains("cannot load"));
        #[cfg(unix)]
        if let Some(library) = build_plugin(dir.path()) {
            let unknown = VstInstance::load(
                &spec(&library, vec![("Nope".into(), 1.0)], None),
                dir.path(),
                48_000.0,
            );
            assert!(unknown.err().unwrap().contains("no parameter 'Nope'"));
        }
    }
}
