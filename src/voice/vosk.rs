//! libvosk, loaded at run time (the assistant is optional; nothing links against it).

use std::ffi::{c_char, c_float, c_int, c_short, c_void, CStr, CString};
use std::path::Path;

type ModelNew = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type ModelFree = unsafe extern "C" fn(*mut c_void);
type RecNew = unsafe extern "C" fn(*mut c_void, c_float) -> *mut c_void;
type RecNewGrm = unsafe extern "C" fn(*mut c_void, c_float, *const c_char) -> *mut c_void;
type RecAccept = unsafe extern "C" fn(*mut c_void, *const c_short, c_int) -> c_int;
type RecText = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type RecFree = unsafe extern "C" fn(*mut c_void);
type RecReset = unsafe extern "C" fn(*mut c_void);
type SetLog = unsafe extern "C" fn(c_int);
type RecSetWords = unsafe extern "C" fn(*mut c_void, c_int);

pub struct Vosk {
    _lib: libloading::Library,
    model_new: ModelNew,
    model_free: ModelFree,
    rec_new: RecNew,
    rec_new_grm: RecNewGrm,
    accept: RecAccept,
    result: RecText,
    partial: RecText,
    final_result: RecText,
    rec_free: RecFree,
    set_words: RecSetWords,
    reset: RecReset,
}

unsafe impl Send for Vosk {}
unsafe impl Sync for Vosk {}

impl Vosk {
    /// Loads `libvosk.dll` from `dir` (its MinGW runtime DLLs sit next to it).
    pub fn load(dir: &Path, log: bool) -> Result<Self, String> {
        let path = dir.join("libvosk.dll");
        #[cfg(windows)]
        let lib = unsafe {
            // LOAD_WITH_ALTERED_SEARCH_PATH: its dependencies are found in its own folder.
            libloading::os::windows::Library::load_with_flags(&path, 0x0000_0008).map(libloading::Library::from)
        };
        #[cfg(not(windows))]
        let lib = unsafe { libloading::Library::new(&path) };
        let lib = lib.map_err(|e| format!("no se pudo cargar {}: {e}", path.display()))?;
        unsafe {
            macro_rules! sym {
                ($name:literal) => {
                    *lib.get($name).map_err(|e| format!("{}: {e}", String::from_utf8_lossy($name)))?
                };
            }
            let set_log: SetLog = sym!(b"vosk_set_log_level\0");
            set_log(if log { 0 } else { -1 });
            Ok(Self {
                model_new: sym!(b"vosk_model_new\0"),
                model_free: sym!(b"vosk_model_free\0"),
                rec_new: sym!(b"vosk_recognizer_new\0"),
                rec_new_grm: sym!(b"vosk_recognizer_new_grm\0"),
                accept: sym!(b"vosk_recognizer_accept_waveform_s\0"),
                result: sym!(b"vosk_recognizer_result\0"),
                partial: sym!(b"vosk_recognizer_partial_result\0"),
                final_result: sym!(b"vosk_recognizer_final_result\0"),
                rec_free: sym!(b"vosk_recognizer_free\0"),
                set_words: sym!(b"vosk_recognizer_set_words\0"),
                reset: sym!(b"vosk_recognizer_reset\0"),
                _lib: lib,
            })
        }
    }

    pub fn model(&self, dir: &Path) -> Result<Model<'_>, String> {
        let path = CString::new(dir.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let raw = unsafe { (self.model_new)(path.as_ptr()) };
        if raw.is_null() {
            return Err(format!("no se pudo abrir el modelo {}", dir.display()));
        }
        Ok(Model { vosk: self, raw })
    }
}

pub struct Model<'a> {
    vosk: &'a Vosk,
    raw: *mut c_void,
}

impl Drop for Model<'_> {
    fn drop(&mut self) {
        unsafe { (self.vosk.model_free)(self.raw) }
    }
}

impl<'a> Model<'a> {
    /// A recognizer limited to `phrases` (plus "[unk]" for anything else), or free when empty.
    pub fn recognizer(&self, rate: f32, phrases: &[&str]) -> Result<Recognizer<'a>, String> {
        let raw = if phrases.is_empty() {
            unsafe { (self.vosk.rec_new)(self.raw, rate) }
        } else {
            let grammar = serde_json::to_string(&phrases).unwrap();
            let grammar = CString::new(grammar).map_err(|e| e.to_string())?;
            unsafe { (self.vosk.rec_new_grm)(self.raw, rate, grammar.as_ptr()) }
        };
        if raw.is_null() {
            return Err("no se pudo crear el reconocedor".into());
        }
        // Final results carry each word's confidence.
        unsafe { (self.vosk.set_words)(raw, 1) };
        Ok(Recognizer { vosk: self.vosk, raw, words: Vec::new() })
    }
}

pub struct Recognizer<'a> {
    vosk: &'a Vosk,
    raw: *mut c_void,
    /// The words of the last final result, with their confidence (0..1).
    pub words: Vec<(String, f32)>,
}

impl Drop for Recognizer<'_> {
    fn drop(&mut self) {
        unsafe { (self.vosk.rec_free)(self.raw) }
    }
}

fn text_of(json: *const c_char, key: &str) -> String {
    if json.is_null() {
        return String::new();
    }
    let raw = unsafe { CStr::from_ptr(json) }.to_string_lossy();
    serde_json::from_str::<serde_json::Value>(&raw).ok().and_then(|v| v.get(key).and_then(|t| t.as_str()).map(str::to_string)).unwrap_or_default()
}

fn words_of(json: *const c_char) -> Vec<(String, f32)> {
    if json.is_null() {
        return Vec::new();
    }
    let raw = unsafe { CStr::from_ptr(json) }.to_string_lossy();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else { return Vec::new() };
    value
        .get("result")
        .and_then(|r| r.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|w| Some((w.get("word")?.as_str()?.to_string(), w.get("conf")?.as_f64()? as f32)))
                .collect()
        })
        .unwrap_or_default()
}

impl Recognizer<'_> {
    /// Feeds 16-bit samples; Some(text) when an utterance ended (its words in `words`).
    pub fn feed(&mut self, samples: &[i16]) -> Option<String> {
        let done = unsafe { (self.vosk.accept)(self.raw, samples.as_ptr(), samples.len() as c_int) };
        if done != 1 {
            return None;
        }
        let json = unsafe { (self.vosk.result)(self.raw) };
        self.words = words_of(json);
        Some(text_of(json, "text"))
    }
    #[allow(dead_code)]
    pub fn partial(&self) -> String {
        text_of(unsafe { (self.vosk.partial)(self.raw) }, "partial")
    }
    pub fn finish(&mut self) -> String {
        let json = unsafe { (self.vosk.final_result)(self.raw) };
        self.words = words_of(json);
        text_of(json, "text")
    }
    pub fn reset(&mut self) {
        unsafe { (self.vosk.reset)(self.raw) }
    }
}
