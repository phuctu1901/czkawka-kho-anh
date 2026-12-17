//! Enables the model-dependent tests only when `KHO_ANH_ML_MODELS` points at downloaded models.
fn main() {
    println!("cargo::rerun-if-env-changed=KHO_ANH_ML_MODELS");
    println!("cargo::rustc-check-cfg=cfg(kho_anh_ml_models)");
    if std::env::var_os("KHO_ANH_ML_MODELS").is_some() {
        println!("cargo::rustc-cfg=kho_anh_ml_models");
    }
}
