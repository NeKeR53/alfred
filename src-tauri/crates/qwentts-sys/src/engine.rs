use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

use super::e5::E5Config;
use super::laya::{LayaConfig, WeightCb};

/// `QT_ABI_VERSION` de `qwen.h`, dont les structures suivent.
const ABI: c_int = 6;

#[repr(C)]
pub(crate) struct InitParams {
    abi_version: c_int,
    talker_path: *const c_char,
    codec_path: *const c_char,
    use_fa: bool,
    clamp_fp16: bool,
    max_batch: c_int,
    codec_chunk_sec: f32,
    device: *const c_char,
}

#[repr(C)]
pub(crate) struct VoiceRef {
    spk: *mut f32,
    spk_dim: c_int,
    codes: *mut i32,
    codes_t: c_int,
    num_codebooks: c_int,
}

#[repr(C)]
pub(crate) struct Audio {
    samples: *mut f32,
    n_samples: c_int,
    sample_rate: c_int,
    channels: c_int,
}

pub(crate) type CancelCb = extern "C" fn(*mut c_void) -> bool;
pub(crate) type ChunkCb = extern "C" fn(*const f32, c_int, *mut c_void) -> bool;

#[repr(C)]
pub(crate) struct TtsParams {
    abi_version: c_int,
    text: *const c_char,
    lang: *const c_char,
    instruct: *const c_char,
    speaker: *const c_char,
    ref_audio: *const f32,
    ref_n_samples: c_int,
    ref_text: *const c_char,
    seed: i64,
    max_new_tokens: c_int,
    temperature: f32,
    top_k: c_int,
    top_p: f32,
    repetition_penalty: f32,
    subtalker_temperature: f32,
    subtalker_top_k: c_int,
    subtalker_top_p: f32,
    dump_dir: *const c_char,
    cancel: Option<CancelCb>,
    cancel_user_data: *mut c_void,
    on_chunk: Option<ChunkCb>,
    on_chunk_user_data: *mut c_void,
    ref_spk_emb: *const f32,
    ref_spk_dim: c_int,
    ref_codes: *const i32,
    ref_t: c_int,
}

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case)]
        pub(crate) struct Api {
            $(pub(crate) $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            /// La DLL reste chargée aussi longtemps que ses fonctions.
            #[cfg(windows)]
            _library: libloading::Library,
        }

        #[cfg(not(windows))]
        mod linked {
            use super::*;
            extern "C" {
                $(pub fn $name($(_: $arg),*) $(-> $ret)?;)*
            }
        }

        #[cfg(not(windows))]
        pub(crate) fn load(_cpu_only: bool) -> Result<Api, String> {
            Ok(Api { $($name: linked::$name,)* })
        }

        #[cfg(windows)]
        fn load_from(library: libloading::Library) -> Result<Api, String> {
            // SAFETY : les signatures sont celles de `qwen.h`, à l'ABI vérifiée par `qt_init`.
            unsafe {
                Ok(Api {
                    $($name: *library.get(concat!(stringify!($name), "\0").as_bytes()).map_err(|error| error.to_string())?,)*
                    _library: library,
                })
            }
        }
    };
}

api! {
    qt_init_default_params: fn(*mut InitParams);
    qt_init: fn(*const InitParams) -> *mut c_void;
    qt_free: fn(*mut c_void);
    qt_last_error: fn() -> *const c_char;
    qt_extract_voice_ref: fn(*mut c_void, *const f32, c_int, *mut VoiceRef) -> c_int;
    qt_voice_ref_free: fn(*mut VoiceRef);
    qt_tts_default_params: fn(*mut TtsParams);
    qt_synthesize: fn(*mut c_void, *const TtsParams, *mut Audio) -> c_int;
    qt_audio_free: fn(*mut Audio);
    laya_init: fn(*const LayaConfig, bool, c_int, WeightCb, *mut c_void) -> *mut c_void;
    laya_run: fn(*mut c_void, *const f32, c_int, c_int, *const i32, c_int, *mut f32) -> bool;
    laya_device: fn(*const c_void) -> *const c_char;
    laya_free: fn(*mut c_void);
    laya_last_error: fn() -> *const c_char;
    e5_init: fn(*const E5Config, bool, c_int, WeightCb, *mut c_void) -> *mut c_void;
    e5_run: fn(*mut c_void, *const f32, *const i32, c_int, *mut f32) -> bool;
    e5_device: fn(*const c_void) -> *const c_char;
    e5_free: fn(*mut c_void);
    e5_last_error: fn() -> *const c_char;
}

/// `qwen-vulkan.dll`, puis `qwen-cpu.dll` : dans `qwen/` à côté de l'exécutable (installeur), sinon au dossier du build.
/// La première ne se charge pas sur un PC sans Vulkan.
#[cfg(windows)]
pub(crate) fn load(cpu_only: bool) -> Result<Api, String> {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("qwen")));
    let dirs: Vec<std::path::PathBuf> = beside.into_iter().chain([env!("QWENTTS_LIB_DIR").into()]).collect();
    let names: &[&str] = if cpu_only { &["qwen-cpu.dll"] } else { &["qwen-vulkan.dll", "qwen-cpu.dll"] };
    let mut failure = "bibliothèque de la voix introuvable".to_string();
    for name in names {
        for path in dirs.iter().map(|dir| dir.join(name)).filter(|path| path.is_file()) {
            // SAFETY : une bibliothèque livrée avec Alfred, sans code d'initialisation particulier.
            match unsafe { libloading::Library::new(&path) } {
                Ok(library) => return load_from(library),
                Err(error) => failure = format!("{name} : {error}"),
            }
        }
    }
    Err(failure)
}

/// Le modèle chargé. Un seul fil l'emploie à la fois.
pub struct Engine {
    api: Api,
    context: *mut c_void,
}

// SAFETY : `qt_synthesize` peut être appelée de n'importe quel fil ; `Engine` n'est pas `Sync`, donc un seul à la fois.
unsafe impl Send for Engine {}

/// La voix clonée d'un enregistrement : son empreinte, ses codes et ce qui y est dit.
pub struct Voice {
    speaker: Vec<f32>,
    codes: Vec<i32>,
    frames: c_int,
    text: CString,
}

fn c_string(text: &str) -> Result<CString, String> {
    CString::new(text.replace('\0', " ")).map_err(|error| error.to_string())
}

impl Engine {
    /// Charge le modèle et son codec, sur la carte graphique si possible, ou sur le processeur seul.
    pub fn load(talker: &Path, codec: &Path, cpu_only: bool) -> Result<Self, String> {
        let api = load(cpu_only)?;
        let path = |path: &Path| c_string(path.to_str().ok_or("chemin de modèle illisible")?);
        let (talker, codec, cpu) = (path(talker)?, path(codec)?, c"CPU");
        // SAFETY : structure remplie par la bibliothèque, chaînes vivantes pendant l'appel.
        unsafe {
            let mut params: InitParams = std::mem::zeroed();
            (api.qt_init_default_params)(&mut params);
            if params.abi_version != ABI {
                return Err(format!("version {} de qwentts.cpp inattendue", params.abi_version));
            }
            params.talker_path = talker.as_ptr();
            params.codec_path = codec.as_ptr();
            if cpu_only {
                params.device = cpu.as_ptr();
            }
            let context = (api.qt_init)(&params);
            if context.is_null() {
                return Err(last_error(&api));
            }
            Ok(Self { api, context })
        }
    }

    /// Clone la voix d'un enregistrement mono à [`RATE`](crate::RATE), où `text` est dit.
    pub fn clone_voice(&self, samples: &[f32], text: &str) -> Result<Voice, String> {
        let text = c_string(text)?;
        // SAFETY : les tampons rendus sont copiés avant d'être libérés.
        unsafe {
            let mut reference: VoiceRef = std::mem::zeroed();
            if (self.api.qt_extract_voice_ref)(self.context, samples.as_ptr(), samples.len() as c_int, &mut reference) != 0 {
                return Err(last_error(&self.api));
            }
            let codes = reference.num_codebooks as usize * reference.codes_t as usize;
            let voice = Voice {
                speaker: std::slice::from_raw_parts(reference.spk, reference.spk_dim as usize).to_vec(),
                codes: std::slice::from_raw_parts(reference.codes, codes).to_vec(),
                frames: reference.codes_t,
                text,
            };
            (self.api.qt_voice_ref_free)(&mut reference);
            Ok(voice)
        }
    }

    /// Dit `text` ; `chunk` reçoit le son au fil du calcul et l'arrête en rendant `false`. `cancelled` est consulté
    /// à chaque pas. Rend `false` si l'un des deux a arrêté le calcul.
    pub fn speak(
        &self,
        voice: &Voice,
        text: &str,
        language: &str,
        mut chunk: impl FnMut(&[f32]) -> bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<bool, String> {
        struct Calls<'a> {
            chunk: &'a mut dyn FnMut(&[f32]) -> bool,
            cancelled: &'a dyn Fn() -> bool,
        }
        // Une panique ne traverse pas le C : elle arrête la phrase.
        extern "C" fn on_chunk(samples: *const f32, count: c_int, data: *mut c_void) -> bool {
            // SAFETY : `data` est le `Calls` de l'appel en cours, employé par un seul fil de calcul.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                let calls = &mut *(data as *mut Calls);
                (calls.chunk)(std::slice::from_raw_parts(samples, count.max(0) as usize))
            }))
            .unwrap_or(false)
        }
        extern "C" fn on_cancel(data: *mut c_void) -> bool {
            // SAFETY : comme ci-dessus.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { ((*(data as *const Calls)).cancelled)() })).unwrap_or(true)
        }
        const CANCELLED: c_int = -5;
        let (text, language) = (c_string(text)?, c_string(language)?);
        let mut calls = Calls { chunk: &mut chunk, cancelled: &cancelled };
        let data = &mut calls as *mut Calls as *mut c_void;
        // SAFETY : tout ce que `params` désigne vit jusqu'à la fin de l'appel, qui est bloquant.
        unsafe {
            let mut params: TtsParams = std::mem::zeroed();
            (self.api.qt_tts_default_params)(&mut params);
            params.text = text.as_ptr();
            params.lang = language.as_ptr();
            params.ref_text = voice.text.as_ptr();
            params.ref_spk_emb = voice.speaker.as_ptr();
            params.ref_spk_dim = voice.speaker.len() as c_int;
            params.ref_codes = voice.codes.as_ptr();
            params.ref_t = voice.frames;
            // 80 s de son : une phrase qui n'en finit pas est un calcul parti en boucle.
            params.max_new_tokens = 1000;
            params.on_chunk = Some(on_chunk);
            params.on_chunk_user_data = data;
            params.cancel = Some(on_cancel);
            params.cancel_user_data = data;
            let mut audio: Audio = std::mem::zeroed();
            let status = (self.api.qt_synthesize)(self.context, &params, &mut audio);
            (self.api.qt_audio_free)(&mut audio);
            match status {
                0 => Ok(true),
                CANCELLED => Ok(false),
                _ => Err(last_error(&self.api)),
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY : contexte rendu par `qt_init`, libéré une fois.
        unsafe { (self.api.qt_free)(self.context) }
    }
}

fn last_error(api: &Api) -> String {
    api_error(api.qt_last_error)
}

pub(crate) fn api_error(message: unsafe extern "C" fn() -> *const c_char) -> String {
    // SAFETY : chaîne de la bibliothèque, lue tout de suite.
    let text = unsafe {
        let pointer = message();
        if pointer.is_null() { String::new() } else { CStr::from_ptr(pointer).to_string_lossy().into_owned() }
    };
    if text.trim().is_empty() { "échec sans message".into() } else { text }
}
