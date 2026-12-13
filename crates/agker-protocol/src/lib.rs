//! Single source of truth for what web and core exchange. Nothing here does I/O.
use serde::{Deserialize, Serialize};

pub mod methods;
pub mod workspace;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Health {
    pub ok: bool,
    pub core: Option<CoreInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreInfo {
    pub port: u16,
    pub protocol_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub port: u16,
    pub token: String,
    pub protocol_version: u32,
}
