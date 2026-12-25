//! What the Mistel app does without its window: port cheats to a new game version, release new versions, keep and
//! use signing keys, check files, and index the player's library. The Tauri commands call the plain functions here and
//! hand their serde types to the window as they are.
//!
//! The tools give the same results as the Python tools in `tools/mistel` (`app/core/tests/parity.py` runs both), on
//! top of the `.mncf` library in `format/lib/rust`. Long runs (a port, a library scan) take a [`Progress`] callback
//! and a [`Cancel`] flag.

#![deny(unsafe_code)]

pub mod agent;
pub mod check;
pub mod content_patch;
pub mod display_plan;
pub mod dump;
pub mod dump_link;
pub mod error;
pub mod keys;
pub mod keystore;
pub mod kit_cert;
pub mod kit_controls;
pub mod kit_export;
pub mod kit_verify;
pub mod kit_workflows;
pub mod lab;
pub mod library;
pub mod pack;
pub mod port;
pub mod problem;
pub mod profile_edit;
pub mod project;
pub mod recomp;
pub mod release;
pub mod targets;
pub mod text;
pub mod toml_roundtrip;
pub mod trust;

use std::sync::atomic::{AtomicBool, Ordering};

pub use error::{Error, Result};
pub use zeroize::Zeroizing;

/// A 32-byte Ed25519 secret key, wiped from memory when dropped.
pub type Seed = zeroize::Zeroizing<[u8; 32]>;

/// Hears how far a long run is: (done, total).
pub type Progress<'a> = dyn Fn(usize, usize) + Send + Sync + 'a;

/// A flag a long run looks at between steps; set it from another thread to stop the run with [`Error::Cancelled`].
#[derive(Debug, Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
