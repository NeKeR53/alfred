//! llama.cpp et libmtmd pour Alfred : la compréhension des images ([`Vision`] : un modèle et son projecteur d'images,
//! une question sur une image) et le lecteur des décisions apprises ([`Reader`] : un texte lu d'une traite, les états
//! cachés de quelques couches, sans génération).

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

/// Le moteur est compilé pour cet ordinateur (Mac, Windows x64).
pub fn available() -> bool {
    cfg!(llamavl)
}

/// `VL_ABI_VERSION` de `vl/vl.h`.
const ABI: c_int = 2;

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case, dead_code)]
        struct Api {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            /// La DLL reste chargée aussi longtemps que ses fonctions.
            #[cfg(windows)]
            _library: libloading::Library,
        }

        #[cfg(all(llamavl, not(windows)))]
        mod linked {
            use super::*;
            extern "C" {
                $(pub fn $name($(_: $arg),*) $(-> $ret)?;)*
            }
        }

        #[cfg(all(llamavl, not(windows)))]
        fn load(_cpu_only: bool) -> Result<Api, String> {
            Ok(Api { $($name: linked::$name,)* })
        }

        #[cfg(all(llamavl, windows))]
        fn load_from(library: libloading::Library) -> Result<Api, String> {
            // SAFETY : les signatures sont celles de `vl.h`, à l'ABI vérifiée par `vl_abi_version`.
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
    vl_abi_version: fn() -> c_int;
    vl_init: fn(*const c_char, *const c_char, bool, c_int, c_int, c_int) -> *mut c_void;
    vl_device: fn(*const c_void) -> *const c_char;
    vl_ask: fn(*mut c_void, *const u8, u32, u32, *const c_char, *const c_char, c_int, *mut c_int, *mut c_int) -> *mut c_char;
    vl_string_free: fn(*mut c_char);
    vl_free: fn(*mut c_void);
    vl_last_error: fn() -> *const c_char;
    vr_init: fn(*const c_char, bool, c_int, c_int) -> *mut c_void;
    vr_device: fn(*const c_void) -> *const c_char;
    vr_n_embd: fn(*const c_void) -> c_int;
    vr_n_layer: fn(*const c_void) -> c_int;
    vr_n_ctx: fn(*const c_void) -> c_int;
    vr_tokenize: fn(*const c_void, *const c_char, c_int, *mut i32, c_int) -> c_int;
    vr_read: fn(*mut c_void, *const i32, c_int, *const i32, c_int, *mut f32) -> c_int;
    vr_free: fn(*mut c_void);
}

/// `vl-vulkan.dll`, puis `vl-cpu.dll` : dans `vl/` à côté de l'exécutable (installeur), sinon au dossier du build. La
/// première ne se charge pas sur un PC sans Vulkan.
#[cfg(all(llamavl, windows))]
fn load(cpu_only: bool) -> Result<Api, String> {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("vl")));
    let dirs: Vec<std::path::PathBuf> = beside.into_iter().chain([env!("LLAMAVL_LIB_DIR").into()]).collect();
    let names: &[&str] = if cpu_only { &["vl-cpu.dll"] } else { &["vl-vulkan.dll", "vl-cpu.dll"] };
    let mut failure = "bibliothèque de la compréhension des images introuvable".to_string();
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

#[cfg(not(llamavl))]
fn load(_cpu_only: bool) -> Result<Api, String> {
    Err("la compréhension des images en local n'existe pas sur ce système".into())
}

/// Réglages du chargement.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Sans carte graphique.
    pub cpu_only: bool,
    pub threads: i32,
    /// Jetons de contexte : image, question et réponse.
    pub context: i32,
    /// Plafond des jetons d'une image ; 0 : celui du modèle.
    pub image_max_tokens: i32,
}

/// Une réponse, et ce qu'elle a coûté en jetons.
#[derive(Clone, Debug)]
pub struct Answer {
    pub text: String,
    pub image_tokens: i32,
    pub answer_tokens: i32,
}

/// Le modèle chargé. Un seul fil l'emploie à la fois.
pub struct Vision {
    api: Api,
    context: *mut c_void,
}

// SAFETY : le modèle peut servir depuis n'importe quel fil ; `Vision` n'est pas `Sync`, donc un seul à la fois.
unsafe impl Send for Vision {}

fn c_string(text: &str) -> Result<CString, String> {
    CString::new(text.replace('\0', " ")).map_err(|error| error.to_string())
}

impl Api {
    fn last_error(&self) -> String {
        // SAFETY : chaîne du fil appelant, valable jusqu'au prochain appel.
        let text = unsafe { (self.vl_last_error)() };
        if text.is_null() {
            return "erreur inconnue".into();
        }
        unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
    }
}

impl Vision {
    /// Charge le modèle de langue et son projecteur d'images, sur la carte graphique si possible.
    pub fn load(model: &Path, mmproj: &Path, options: Options) -> Result<Self, String> {
        let api = load(options.cpu_only)?;
        // SAFETY : fonction sans argument.
        let abi = unsafe { (api.vl_abi_version)() };
        if abi != ABI {
            return Err(format!("bibliothèque de la compréhension des images à l'ABI {abi}"));
        }
        let path = |path: &Path| c_string(path.to_str().ok_or("chemin de modèle illisible")?);
        let (model, mmproj) = (path(model)?, path(mmproj)?);
        // SAFETY : chemins valides jusqu'au retour.
        let context = unsafe {
            (api.vl_init)(model.as_ptr(), mmproj.as_ptr(), options.cpu_only, options.threads, options.context, options.image_max_tokens)
        };
        if context.is_null() {
            return Err(api.last_error());
        }
        Ok(Self { api, context })
    }

    /// Où se fait le calcul : « Metal », « Vulkan0 », « CPU ».
    pub fn device(&self) -> String {
        // SAFETY : chaîne gardée par le contexte.
        unsafe { CStr::from_ptr((self.api.vl_device)(self.context)) }.to_string_lossy().into_owned()
    }

    /// Répond à `question` sur une image en pixels RVB (3 octets par pixel).
    pub fn ask(&mut self, rgb: &[u8], width: u32, height: u32, system: Option<&str>, question: &str, max_tokens: i32) -> Result<Answer, String> {
        if rgb.len() != width as usize * height as usize * 3 || width == 0 || height == 0 {
            return Err("image invalide".into());
        }
        let question = c_string(question)?;
        let system = system.map(c_string).transpose()?;
        let (mut image_tokens, mut answer_tokens) = (0, 0);
        // SAFETY : tampons valides jusqu'au retour ; la réponse est libérée par vl_string_free.
        let text = unsafe {
            (self.api.vl_ask)(
                self.context,
                rgb.as_ptr(),
                width,
                height,
                system.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
                question.as_ptr(),
                max_tokens,
                &mut image_tokens,
                &mut answer_tokens,
            )
        };
        if text.is_null() {
            return Err(self.api.last_error());
        }
        let answer = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
        unsafe { (self.api.vl_string_free)(text) };
        Ok(Answer { text: answer, image_tokens, answer_tokens })
    }
}

impl Drop for Vision {
    fn drop(&mut self) {
        // SAFETY : contexte rendu par vl_init, libéré une fois.
        unsafe { (self.api.vl_free)(self.context) };
    }
}

/// Réglages du lecteur.
#[derive(Clone, Copy, Debug)]
pub struct ReaderOptions {
    /// Sans carte graphique.
    pub cpu_only: bool,
    pub threads: i32,
    /// Jetons au plus par lecture.
    pub context: i32,
}

/// Un modèle de langue lu sans génération : un texte entre, les sorties de quelques couches en sortent (le flux
/// résiduel de chaque jeton, avant la normalisation finale). Un seul fil l'emploie à la fois.
pub struct Reader {
    api: Api,
    context: *mut c_void,
}

// SAFETY : comme `Vision`, un seul fil à la fois (`Reader` n'est pas `Sync`).
unsafe impl Send for Reader {}

impl Reader {
    /// Charge le modèle (GGUF), sur la carte graphique si possible.
    pub fn load(model: &Path, options: ReaderOptions) -> Result<Self, String> {
        let api = load(options.cpu_only)?;
        // SAFETY : fonction sans argument.
        let abi = unsafe { (api.vl_abi_version)() };
        if abi != ABI {
            return Err(format!("bibliothèque de llama.cpp à l'ABI {abi}"));
        }
        let model = c_string(model.to_str().ok_or("chemin de modèle illisible")?)?;
        // SAFETY : chemin valide jusqu'au retour.
        let context = unsafe { (api.vr_init)(model.as_ptr(), options.cpu_only, options.threads, options.context) };
        if context.is_null() {
            return Err(api.last_error());
        }
        Ok(Self { api, context })
    }

    /// Où se fait le calcul : « Metal », « Vulkan0 », « CPU ».
    pub fn device(&self) -> String {
        // SAFETY : chaîne gardée par le contexte.
        unsafe { CStr::from_ptr((self.api.vr_device)(self.context)) }.to_string_lossy().into_owned()
    }

    /// Largeur des états cachés.
    pub fn width(&self) -> usize {
        // SAFETY : contexte valide.
        unsafe { (self.api.vr_n_embd)(self.context) }.max(0) as usize
    }

    /// Nombre de couches du modèle.
    pub fn layers(&self) -> usize {
        // SAFETY : contexte valide.
        unsafe { (self.api.vr_n_layer)(self.context) }.max(0) as usize
    }

    /// Jetons au plus par lecture.
    pub fn context(&self) -> usize {
        // SAFETY : contexte valide.
        unsafe { (self.api.vr_n_ctx)(self.context) }.max(0) as usize
    }

    /// Les jetons d'un texte, sans jeton spécial ajouté ni interprété.
    pub fn tokenize(&self, text: &str) -> Result<Vec<i32>, String> {
        let length = c_int::try_from(text.len()).map_err(|_| "texte trop long".to_string())?;
        let mut tokens = vec![0i32; text.len() + 8];
        for _ in 0..2 {
            let capacity = c_int::try_from(tokens.len()).map_err(|_| "texte trop long".to_string())?;
            // SAFETY : le texte n'a pas besoin de zéro final (longueur donnée) ; le tampon fait `capacity` jetons.
            let count = unsafe { (self.api.vr_tokenize)(self.context, text.as_ptr().cast(), length, tokens.as_mut_ptr(), capacity) };
            if count >= 0 {
                tokens.truncate(count as usize);
                return Ok(tokens);
            }
            tokens.resize((-count) as usize, 0);
        }
        Err("découpage en jetons impossible".into())
    }

    /// Lit `tokens` d'une traite et rend, pour chaque couche de `layers` (indices à partir de 0), la sortie de chaque
    /// jeton : `layers.len()` × `tokens.len()` × [`Reader::width`] flottants, couche après couche.
    pub fn read(&mut self, tokens: &[i32], layers: &[i32]) -> Result<Vec<f32>, String> {
        if tokens.is_empty() || tokens.len() > self.context() {
            return Err(format!("{} jetons : la lecture en prend de 1 à {}", tokens.len(), self.context()));
        }
        let mut out = vec![0f32; layers.len() * tokens.len() * self.width()];
        // SAFETY : tampons valides jusqu'au retour ; `out` a la taille que vr_read écrit.
        let status = unsafe {
            (self.api.vr_read)(self.context, tokens.as_ptr(), tokens.len() as c_int, layers.as_ptr(), layers.len() as c_int, out.as_mut_ptr())
        };
        if status != 0 {
            return Err(self.api.last_error());
        }
        Ok(out)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY : contexte rendu par vr_init, libéré une fois.
        unsafe { (self.api.vr_free)(self.context) };
    }
}
