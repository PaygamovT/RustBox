//! Start the connection to the PC for the app and the desktop preview.

use std::path::PathBuf;
use std::sync::Arc;

use rustbox_protocol::{PairData, DEFAULT_PHONE_PORT};

use super::{AppOptions, ANDROID_PACKAGE};
use crate::core::engine::Engine;
use crate::core::manager::{self, Handle, ManagerConfig};
use crate::core::storage::{FileStorage, MemStorage, Storage};

fn default_data_dir(android: bool) -> PathBuf {
    if android {
        return PathBuf::from(format!("/data/data/{ANDROID_PACKAGE}/files"));
    }
    std::env::var_os("APPDATA")
        .map(|d| PathBuf::from(d).join("RustBoxPhone"))
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("rustbox-phone"))
        })
        .unwrap_or_else(std::env::temp_dir)
}

pub fn start_manager(opts: &AppOptions, engine: &Option<Arc<Engine>>) -> Handle {
    let mut cfg = ManagerConfig {
        device_name: if opts.android {
            "Android phone".into()
        } else {
            "RustBox desktop preview".into()
        },
        plain_port: DEFAULT_PHONE_PORT,
        search_lan: true,
        engine: engine.clone(),
        ..ManagerConfig::default()
    };
    let storage: Arc<dyn Storage> = match &opts.key {
        Some(key) => {
            if let Some((host, port)) = &opts.agent {
                cfg.plain_host = host.clone();
                cfg.plain_port = *port;
            }
            Arc::new(MemStorage::new(Some(PairData {
                pc: "dev agent".into(),
                key: key.clone(),
                ..PairData::default()
            })))
        }
        None => {
            if let Some((host, port)) = &opts.agent {
                cfg.plain_host = host.clone();
                cfg.plain_port = *port;
            }
            let dir = opts
                .data_dir
                .clone()
                .unwrap_or_else(|| default_data_dir(opts.android));
            Arc::new(FileStorage::new(dir))
        }
    };
    manager::start_thread(storage, cfg)
}
