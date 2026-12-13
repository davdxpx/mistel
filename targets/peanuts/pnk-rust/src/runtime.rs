//! Parser for typed `profile/runtime.toml` (`format = "pnk-runtime/1"`).

use std::collections::BTreeMap;

use mncf::value::{Table, Value};

use crate::error::PnkError;
use crate::manifest::{opt_str, opt_table, parse_strict_toml, req_str, req_table};

const ENGINE_FAMILIES: &[&str] =
    &["sead", "unity_2018", "unity_2020", "ue4", "ue5", "monolith", "re_engine", "ktgl", "custom"];

const MEM_MODES: &[&str] = &["standard", "large_pool", "sparse_heavy"];

const DRIVER_BACKENDS: &[&str] = &["turnip", "qualcomm_stock", "mali_stock", "mali_panvk", "xclipse"];

/// Memory sizing facts declared under `[memory]` in `profile/runtime.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuntimeMemory {
    pub app_pool_bytes: Option<u64>,
    pub heap_size_bytes: Option<u64>,
    pub stack_size_kb: Option<u32>,
    pub mem_mode: Option<String>,
}

/// Typed runtime policy configuration parsed from `profile/runtime.toml` (`pnk-runtime/1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeConfig {
    pub engine_family: String,
    pub engine_preset: Option<String>,
    pub memory: RuntimeMemory,
    pub policies_gpu: BTreeMap<String, String>,
    pub policies_nvn: BTreeMap<String, String>,
    pub policies_host: BTreeMap<String, String>,
    pub spin_budget_us: Option<u32>,
    pub policies_power: BTreeMap<String, String>,
    pub driver_overrides: BTreeMap<String, BTreeMap<String, String>>,
    pub legacy_env: BTreeMap<String, String>,
}

fn opt_u64(t: &Table, key: &str, scope: &str) -> Result<Option<u64>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => match v.as_int() {
            Some(n) if (0..=u64::MAX as i128).contains(&n) => Ok(Some(n as u64)),
            _ => Err(PnkError::new(
                format!("schema:{}.{}", scope, key),
                format!("{}.{} must be a non-negative 64-bit integer", scope, key),
            )),
        },
    }
}

fn opt_u32(t: &Table, key: &str, scope: &str) -> Result<Option<u32>, PnkError> {
    match t.get(key) {
        None => Ok(None),
        Some(v) => match v.as_int() {
            Some(n) if (0..=u32::MAX as i128).contains(&n) => Ok(Some(n as u32)),
            _ => Err(PnkError::new(
                format!("schema:{}.{}", scope, key),
                format!("{}.{} must be a non-negative 32-bit integer", scope, key),
            )),
        },
    }
}

fn parse_scalar_map(tbl: &Table, scope: &str) -> Result<BTreeMap<String, String>, PnkError> {
    let mut out = BTreeMap::new();
    for (k, v) in tbl.iter() {
        let rendered = match v {
            Value::Str(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Float(f) if f.is_finite() => f.to_string(),
            _ => {
                return Err(PnkError::new(
                    format!("schema:{}.{}", scope, k),
                    format!("{}.{} must be a scalar value", scope, k),
                ))
            }
        };
        out.insert(k.to_string(), rendered);
    }
    Ok(out)
}

/// Parses and validates `profile/runtime.toml` (`pnk-runtime/1`).
pub fn parse_runtime_config(bytes: &[u8]) -> Result<RuntimeConfig, PnkError> {
    let doc = parse_strict_toml(bytes, "pnk-runtime/1", "profile/runtime.toml")?;

    let eng = req_table(&doc, "engine", "runtime")?;
    let engine_family = req_str(eng, "family", "engine")?.to_string();
    if !ENGINE_FAMILIES.contains(&engine_family.as_str()) {
        return Err(PnkError::new("schema:engine.family", format!("unknown engine family {:?}", engine_family)));
    }
    let engine_preset = opt_str(eng, "preset", "engine")?.map(str::to_string);

    let memory = match opt_table(&doc, "memory", "runtime")? {
        None => RuntimeMemory::default(),
        Some(m) => {
            let mem_mode = match opt_str(m, "mem_mode", "memory")? {
                Some(s) => {
                    if !MEM_MODES.contains(&s) {
                        return Err(PnkError::new("schema:memory.mem_mode", format!("unknown mem_mode {:?}", s)));
                    }
                    Some(s.to_string())
                }
                None => None,
            };
            RuntimeMemory {
                app_pool_bytes: opt_u64(m, "app_pool_bytes", "memory")?,
                heap_size_bytes: opt_u64(m, "heap_size_bytes", "memory")?,
                stack_size_kb: opt_u32(m, "stack_size_kb", "memory")?,
                mem_mode,
            }
        }
    };

    let mut policies_gpu = BTreeMap::new();
    let mut policies_nvn = BTreeMap::new();
    let mut policies_host = BTreeMap::new();
    let mut spin_budget_us = None;
    let mut policies_power = BTreeMap::new();

    if let Some(pol) = opt_table(&doc, "policies", "runtime")? {
        if let Some(gpu) = opt_table(pol, "gpu", "policies")? {
            policies_gpu = parse_scalar_map(gpu, "policies.gpu")?;
        }
        if let Some(nvn) = opt_table(pol, "nvn", "policies")? {
            policies_nvn = parse_scalar_map(nvn, "policies.nvn")?;
        }
        if let Some(host) = opt_table(pol, "host", "policies")? {
            spin_budget_us = opt_u32(host, "spin_budget_us", "policies.host")?;
            policies_host = parse_scalar_map(host, "policies.host")?;
        }
        if let Some(power) = opt_table(pol, "power", "policies")? {
            policies_power = parse_scalar_map(power, "policies.power")?;
        }
    }

    let mut driver_overrides = BTreeMap::new();
    if let Some(drv) = opt_table(&doc, "driver_overrides", "runtime")? {
        for (backend, val) in drv.iter() {
            if !DRIVER_BACKENDS.contains(&backend) {
                return Err(PnkError::new(
                    "schema:driver_overrides",
                    format!("unknown GPU driver backend {:?}", backend),
                ));
            }
            let sub = val.as_table().ok_or_else(|| {
                PnkError::new("schema:driver_overrides", format!("driver_overrides.{} must be a table", backend))
            })?;
            driver_overrides
                .insert(backend.to_string(), parse_scalar_map(sub, &format!("driver_overrides.{}", backend))?);
        }
    }

    let legacy_env = match opt_table(&doc, "legacy_env", "runtime")? {
        Some(tbl) => parse_scalar_map(tbl, "legacy_env")?,
        None => BTreeMap::new(),
    };

    Ok(RuntimeConfig {
        engine_family,
        engine_preset,
        memory,
        policies_gpu,
        policies_nvn,
        policies_host,
        spin_budget_us,
        policies_power,
        driver_overrides,
        legacy_env,
    })
}
