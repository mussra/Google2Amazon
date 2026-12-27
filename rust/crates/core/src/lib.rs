//! Motor del Organizador Inteligente (port a Rust del motor Python).
//! Sin dependencias de interfaz: la UI (Tauri) y la CLI solo llaman a estas funciones
//! y reciben el progreso por callbacks.
pub mod dup_rules;
pub mod fechas;
pub mod volumenes;
pub mod duplicates;
pub mod filters;
pub mod hashing;
pub mod i18n;
pub mod hash_cache;
pub mod config;
pub mod naming;
pub mod sync;
pub mod mirror;
pub mod papelera;
pub mod omni;
pub mod adb;
pub mod receptor;
pub mod similares;
pub mod regex_wizard;
pub mod sessions;
pub mod informe;
pub mod apagado;
pub mod progreso;
pub mod borrado_dup;
pub mod espacio;
