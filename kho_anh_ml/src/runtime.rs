use std::{
    path::Path,
    sync::{Mutex, OnceLock},
};

use ort::{
    environment::Environment,
    ep,
    session::{
        Session,
        builder::{AutoDevicePolicy, GraphOptimizationLevel},
    },
    value::TensorRef,
};

use crate::error::MlError;

/// Where ONNX Runtime executes a model. Both give the same embeddings (cosine 1.00000 on the test set), so
/// switching does not require re-embedding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backend {
    /// CPU only; the default outside macOS.
    #[cfg_attr(not(target_os = "macos"), default)]
    Cpu,
    /// `CoreML` (Neural Engine / GPU / CPU, chosen by `CoreML`) for the operators it supports, CPU for the rest;
    /// the default on macOS. Falls back to CPU when `CoreML` cannot be registered. Compiled models are cached
    /// under `<models>/coreml-cache`.
    #[cfg_attr(target_os = "macos", default)]
    CoreMl,
}

fn environment() -> Result<&'static Environment, MlError> {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    if let Some(environment) = ENVIRONMENT.get() {
        return Ok(environment);
    }
    let environment = ort::init().with_name("kho_anh_ml").build()?;
    Ok(ENVIRONMENT.get_or_init(|| environment))
}

/// An ONNX session shared between threads; `Session::run` needs `&mut`, so runs are serialized.
#[derive(Debug)]
pub(crate) struct SharedSession(Mutex<Session>);

impl SharedSession {
    pub fn load(model: &Path, backend: Backend, coreml_cache: &Path) -> Result<Self, MlError> {
        let mut builder = Session::builder(environment()?)?
            .with_optimization_level(GraphOptimizationLevel::Level3)?
            .with_intra_threads(std::thread::available_parallelism().map_or(4, usize::from))?
            // Without this ort registers CoreML on its own on macOS, even for `Backend::Cpu`.
            .with_auto_device(AutoDevicePolicy::PreferCPU)?;
        if backend == Backend::CoreMl {
            std::fs::create_dir_all(coreml_cache).map_err(|e| MlError::io(coreml_cache, e))?;
            let coreml = ep::CoreML::default()
                .with_model_format(ep::coreml::ModelFormat::MLProgram)
                .with_compute_units(ep::coreml::ComputeUnits::All)
                .with_model_cache_dir(coreml_cache.display())
                .build();
            builder = builder.with_execution_providers([coreml])?;
        }
        let session = builder.commit_from_file(model)?;
        log::debug!("loaded {model:?} with {backend:?}");
        Ok(Self(Mutex::new(session)))
    }

    /// Runs a single-input, single-output float model and returns the output tensor's shape and data.
    pub fn run_f32(&self, shape: &[i64], input: &[f32]) -> Result<(Vec<i64>, Vec<f32>), MlError> {
        let tensor = TensorRef::from_array_view((shape.to_vec(), input))?;
        let mut session = self.lock()?;
        let outputs = session.run(ort::inputs![tensor])?;
        let output = outputs.values().next().ok_or_else(no_output)?;
        let (out_shape, data) = output.try_extract_tensor::<f32>()?;
        Ok((out_shape.to_vec(), data.to_vec()))
    }

    /// Runs a single-input, single-output model fed with `i32` tokens.
    pub fn run_i32(&self, shape: &[i64], input: &[i32]) -> Result<Vec<f32>, MlError> {
        let tensor = TensorRef::from_array_view((shape.to_vec(), input))?;
        let mut session = self.lock()?;
        let outputs = session.run(ort::inputs![tensor])?;
        let output = outputs.values().next().ok_or_else(no_output)?;
        let (_, data) = output.try_extract_tensor::<f32>()?;
        Ok(data.to_vec())
    }

    /// Runs a single-input model and returns every output as a flat float vector, in graph order.
    pub fn run_all_f32(&self, shape: &[i64], input: &[f32]) -> Result<Vec<Vec<f32>>, MlError> {
        let tensor = TensorRef::from_array_view((shape.to_vec(), input))?;
        let mut session = self.lock()?;
        let outputs = session.run(ort::inputs![tensor])?;
        outputs
            .values()
            .map(|value| Ok(value.try_extract_tensor::<f32>()?.1.to_vec()))
            .collect()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Session>, MlError> {
        self.0
            .lock()
            .map_err(|_| MlError::Runtime("a previous inference panicked".to_string()))
    }
}

fn no_output() -> MlError {
    MlError::Runtime("model returned no output".to_string())
}
