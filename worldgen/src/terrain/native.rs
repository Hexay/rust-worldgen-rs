//! FFI into Rust's own `RustNative.dll` / `libRustNative.so`.
//!
//! The four map generators are not managed code — `GenerateHeight`/`Biome`/`Topology`/`Splat` are
//! thin wrappers over `generate_*` exports. The library imports only KERNEL32 and PSAPI (on Linux,
//! only libc/libm/libstdc++), so it runs outside Unity with nothing but the buffers below.
//!
//! Loaded dynamically rather than link-time so the binary still builds without the game installed.
//! The Linux server build exports the same five names, so only the loader differs — see
//! `docs/deploy/LINUX-WORKER.md`.

use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};

use crate::terrain::Vector3;

type GenerateHeight = unsafe extern "C" fn(
    *mut i16, c_int, Vector3, Vector3, u32, f32, f32, f32, f32, f32, f32, f32, f32, f32,
);

type GenerateBiome = unsafe extern "C" fn(
    *mut u8, c_int, Vector3, Vector3, u32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32,
    *const i16, c_int,
);

type GenerateTopology = unsafe extern "C" fn(
    *mut i32, c_int, Vector3, Vector3, u32, f32, f32, f32, f32, f32, f32, f32, f32, f32,
    *const i16, c_int, *const u8, c_int,
);

type GenerateSplat = unsafe extern "C" fn(
    *mut u8, c_int, Vector3, Vector3, u32, f32, f32, *const i16, c_int, *const u8, c_int,
    *const i32, c_int,
);

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

#[cfg(unix)]
extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// `NativeNoise.Simplex1D` — `snoise1_32`. The layout stages' path widths ride on it, so it is
/// delegated for the same reason the four generators are: the algorithm is x86-64, not IL.
type Simplex1D = unsafe extern "C" fn(f32) -> f32;

/// `NativeNoise.Turbulence` — `turbulence_32`. `PlaceDecorValueNoise`'s cluster mask is fBm over
/// `snoise2_32`, which is x86-64 like everything else in this library, so it is delegated too.
type Turbulence = unsafe extern "C" fn(f32, f32, c_int, f32, f32, f32, f32) -> f32;

pub struct RustNative {
    pub simplex1d: Simplex1D,
    pub(crate) turbulence: Turbulence,
    pub(crate) generate_height: GenerateHeight,
    pub(crate) generate_biome: GenerateBiome,
    pub(crate) generate_topology: GenerateTopology,
    pub(crate) generate_splat: GenerateSplat,
}

impl RustNative {
    pub fn load(path: &str) -> Result<Self, String> {
        let cpath = CString::new(path).map_err(|e| e.to_string())?;
        // SAFETY: `cpath` is NUL-terminated and outlives the call; `open` only hands it to the loader.
        let module = unsafe { open(cpath.as_ptr()) };
        if module.is_null() {
            return Err(format!("cannot load {path}: {}", load_error()));
        }

        use std::mem::transmute;
        type Sym = *mut c_void;
        // SAFETY: `symbol` rejects null and nothing ever unloads the module; the types transcribe the
        // game's `DllImport`s (`Generate*.cs`, `NativeNoise`), true only if `path` really is RustNative.
        unsafe {
            Ok(RustNative {
                simplex1d: transmute::<Sym, Simplex1D>(symbol(module, "snoise1_32")?),
                turbulence: transmute::<Sym, Turbulence>(symbol(module, "turbulence_32")?),
                generate_height: transmute::<Sym, GenerateHeight>(symbol(module, "generate_height")?),
                generate_biome: transmute::<Sym, GenerateBiome>(symbol(module, "generate_biome")?),
                generate_topology: transmute::<Sym, GenerateTopology>(symbol(
                    module,
                    "generate_topology",
                )?),
                generate_splat: transmute::<Sym, GenerateSplat>(symbol(module, "generate_splat")?),
            })
        }
    }
}

fn symbol(module: *mut c_void, name: &str) -> Result<*mut c_void, String> {
    let cname = CString::new(name).map_err(|e| e.to_string())?;
    // SAFETY: `module` is the handle `load` checked non-null, its only caller; `cname` is
    // NUL-terminated and outlives the call.
    let address = unsafe { resolve(module, cname.as_ptr()) };
    if address.is_null() {
        return Err(format!("export {name} not found"));
    }
    Ok(address)
}

#[cfg(windows)]
unsafe fn open(path: *const c_char) -> *mut c_void {
    LoadLibraryA(path)
}

#[cfg(windows)]
unsafe fn resolve(module: *mut c_void, name: *const c_char) -> *mut c_void {
    GetProcAddress(module, name)
}

#[cfg(windows)]
fn load_error() -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }
    // SAFETY: `GetLastError` takes nothing and only reads this thread's last-error slot.
    format!("error {}", unsafe { GetLastError() })
}

/// RTLD_NOW | RTLD_LOCAL — resolve every relocation up front so a missing dependency fails here
/// rather than inside a generator call.
#[cfg(unix)]
unsafe fn open(path: *const c_char) -> *mut c_void {
    dlopen(path, 2)
}

#[cfg(unix)]
unsafe fn resolve(module: *mut c_void, name: *const c_char) -> *mut c_void {
    dlsym(module, name)
}

#[cfg(unix)]
fn load_error() -> String {
    // SAFETY: `dlerror` takes nothing and returns null or a NUL-terminated string.
    let message = unsafe { dlerror() };
    if message.is_null() {
        return "unknown error".to_string();
    }
    // SAFETY: non-null per the check above, and copied out before this thread makes another `dl*`
    // call that could reuse `dlerror`'s buffer.
    unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy().into_owned()
}
