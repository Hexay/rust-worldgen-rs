//! The CUDA context, the compiled kernels, and the simulation state resident on the device.

use std::sync::Arc;

use cudarc::driver::{
    sys, CudaContext, CudaEvent, CudaFunction, CudaSlice, CudaStream, LaunchConfig, PushKernelArg,
};
use cudarc::nvrtc::{compile_ptx_with_opts, CompileOptions};

const BLOCK: u32 = 256;

fn err(what: &str) -> impl Fn(cudarc::driver::DriverError) -> String + '_ {
    move |e| format!("{what}: {e:?}")
}

pub(super) struct Device {
    stream: Arc<CudaStream>,
    water_turn: CudaFunction,
    flux: CudaFunction,
    sweep: CudaFunction,
    transport: CudaFunction,
}

impl Device {
    pub(super) fn open() -> Result<Device, String> {
        // cudarc's dynamic loading panics, rather than erroring, when nvcuda or NVRTC is missing.
        std::panic::catch_unwind(Device::open_unguarded)
            .unwrap_or_else(|_| Err("cannot load the CUDA driver or NVRTC".to_string()))
    }

    fn open_unguarded() -> Result<Device, String> {
        let ctx = CudaContext::new(0).map_err(err("CUDA context"))?;
        let (major, minor) = ctx.compute_capability().map_err(err("compute capability"))?;
        let options = CompileOptions {
            ftz: Some(false),
            prec_sqrt: Some(true),
            prec_div: Some(true),
            fmad: Some(false),
            use_fast_math: Some(false),
            options: vec![format!("--gpu-architecture=compute_{major}{minor}")],
            ..CompileOptions::default()
        };
        let ptx = compile_ptx_with_opts(super::source::source(), options)
            .map_err(|e| format!("NVRTC: {e}"))?;
        let module = ctx.load_module(ptx).map_err(err("load module"))?;
        let function = |name: &str| module.load_function(name).map_err(err("load function"));
        Ok(Device {
            water_turn: function("water_turn")?,
            flux: function("output_flux")?,
            sweep: function("sweep")?,
            transport: function("transport")?,
            stream: ctx.default_stream(),
        })
    }

    pub(super) fn event(&self) -> Result<CudaEvent, String> {
        self.stream.record_event(Some(sys::CUevent_flags::CU_EVENT_DEFAULT)).map_err(err("event"))
    }

    pub(super) fn upload<T: cudarc::driver::DeviceRepr>(&self, host: &[T]) -> Result<CudaSlice<T>, String> {
        self.stream.clone_htod(host).map_err(err("upload"))
    }

    pub(super) fn download<T: cudarc::driver::DeviceRepr + Default + Clone>(
        &self,
        device: &CudaSlice<T>,
    ) -> Result<Vec<T>, String> {
        self.stream.clone_dtoh(device).map_err(err("download"))
    }

    /// `hash_floats` of a device array, through `buffer` a piece at a time so a checkpoint never
    /// holds a whole map on the host.
    pub(super) fn hash(&self, device: &CudaSlice<f32>, buffer: &mut [f32]) -> Result<u64, String> {
        use super::super::diagnostics::{hash_more, FNV_BASIS};
        let mut hash = FNV_BASIS;
        let mut start = 0;
        while start < device.len() {
            let n = buffer.len().min(device.len() - start);
            self.stream
                .memcpy_dtoh(&device.slice(start..start + n), &mut buffer[..n])
                .map_err(err("download"))?;
            self.stream.synchronize().map_err(err("synchronize"))?;
            hash = hash_more(hash, &buffer[..n]);
            start += n;
        }
        Ok(hash)
    }
}

/// Everything an iteration reads or writes, as `State`/`Frame` hold it on the CPU. `height` and
/// `sediment` are the ping-pong pairs `copy_back` swaps.
pub(super) struct Resident {
    pub(super) height: CudaSlice<f32>,
    pub(super) height_dst: CudaSlice<f32>,
    pub(super) water: CudaSlice<f32>,
    pub(super) flux: CudaSlice<f32>,
    pub(super) velocity: CudaSlice<f32>,
    pub(super) sediment: CudaSlice<f32>,
    pub(super) sediment_copy: CudaSlice<f32>,
    /// One element unless materialised; the kernel never touches it then.
    pub(super) angle: CudaSlice<f32>,
    pub(super) min_height: CudaSlice<f32>,
    pub(super) ocean: CudaSlice<u8>,
    pub(super) active: CudaSlice<u32>,
    pub(super) wet: CudaSlice<u32>,
}

/// The scalars every launch takes.
pub(super) struct Scalars {
    pub(super) res: u32,
    pub(super) cell_area: f32,
    pub(super) inv_cell_area: f32,
    pub(super) norm_y: f32,
    pub(super) ocean_level: f32,
    pub(super) materialise: bool,
}

impl Scalars {
    fn cells(&self) -> u32 {
        self.res * self.res
    }

    fn grid(&self) -> LaunchConfig {
        LaunchConfig { grid_dim: (self.cells().div_ceil(BLOCK), 1, 1), block_dim: (BLOCK, 1, 1), shared_mem_bytes: 0 }
    }
}

impl Device {
    pub(super) fn water(&self, s: &Scalars, r: &mut Resident, evaporate: bool, refill: bool) -> Result<(), String> {
        let (n, evaporate, refill) = (s.cells(), i32::from(evaporate), i32::from(refill));
        let mut launch = self.stream.launch_builder(&self.water_turn);
        launch.arg(&mut r.water).arg(&r.height).arg(&r.ocean).arg(&r.wet);
        launch.arg(&s.res).arg(&n).arg(&evaporate).arg(&refill).arg(&s.ocean_level);
        // SAFETY: argument list matches `water_turn` in erosion.cu; every buffer is `n` cells (`wet` is `res` rows).
        unsafe { launch.launch(s.grid()) }.map(drop).map_err(err("water_turn"))
    }

    pub(super) fn flux(&self, s: &Scalars, r: &mut Resident) -> Result<(), String> {
        let n = s.cells();
        let mut launch = self.stream.launch_builder(&self.flux);
        launch.arg(&mut r.flux).arg(&r.height).arg(&r.water).arg(&r.active);
        launch.arg(&s.res).arg(&n).arg(&s.cell_area);
        // SAFETY: argument list matches `output_flux`; `flux` is 4n floats, the rest n cells.
        unsafe { launch.launch(s.grid()) }.map(drop).map_err(err("output_flux"))
    }

    pub(super) fn sweep(&self, s: &Scalars, r: &mut Resident) -> Result<(), String> {
        let (n, materialise) = (s.cells(), i32::from(s.materialise));
        let mut launch = self.stream.launch_builder(&self.sweep);
        launch.arg(&r.flux).arg(&mut r.water).arg(&mut r.velocity).arg(&mut r.sediment);
        launch.arg(&mut r.height_dst).arg(&r.height).arg(&r.min_height).arg(&mut r.angle).arg(&r.active);
        launch.arg(&s.res).arg(&n).arg(&s.inv_cell_area).arg(&s.norm_y).arg(&materialise);
        // SAFETY: argument list matches `sweep`; `angle` is n cells whenever `materialise` is set.
        unsafe { launch.launch(s.grid()) }.map(drop).map_err(err("sweep"))
    }

    pub(super) fn transport(&self, s: &Scalars, r: &mut Resident) -> Result<(), String> {
        let n = s.cells();
        let mut launch = self.stream.launch_builder(&self.transport);
        launch.arg(&mut r.sediment).arg(&r.sediment_copy).arg(&r.velocity).arg(&r.active);
        launch.arg(&s.res).arg(&n);
        // SAFETY: argument list matches `transport`; the gather is clamped to `[0, res)²` in the kernel.
        unsafe { launch.launch(s.grid()) }.map(drop).map_err(err("transport"))
    }
}
