//! `user://` in the browser: files are kept in the page's `localStorage`
//! (base64-encoded, one entry per file, prefixed with the app name).

use std::io;

use rge_core::fs::UserStorage;

use crate::base64::{decode, encode};

pub(crate) struct WebStorage {
    prefix: String,
}

impl WebStorage {
    pub(crate) fn new(app_name: &str) -> Self {
        Self {
            prefix: format!("rge/{app_name}/"),
        }
    }

    fn storage() -> io::Result<web_sys::Storage> {
        web_sys::window()
            .and_then(|w| w.local_storage().ok().flatten())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::Unsupported, "localStorage is not available")
            })
    }
}

fn js_err(e: wasm_bindgen::JsValue) -> io::Error {
    // Usually QuotaExceededError (about 5 MB per site).
    io::Error::other(format!("localStorage: {e:?}"))
}

impl UserStorage for WebStorage {
    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        let key = format!("{}{name}", self.prefix);
        let text = Self::storage()?
            .get_item(&key)
            .map_err(js_err)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("user://{name}")))?;
        decode(&text).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad base64"))
    }

    fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let key = format!("{}{name}", self.prefix);
        Self::storage()?
            .set_item(&key, &encode(data))
            .map_err(js_err)
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        let key = format!("{}{name}", self.prefix);
        let storage = Self::storage()?;
        if storage.get_item(&key).map_err(js_err)?.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("user://{name}"),
            ));
        }
        storage.remove_item(&key).map_err(js_err)
    }

    fn list(&self) -> Vec<String> {
        let Ok(storage) = Self::storage() else {
            return Vec::new();
        };
        let len = storage.length().unwrap_or(0);
        let mut names: Vec<String> = (0..len)
            .filter_map(|i| storage.key(i).ok().flatten())
            .filter_map(|k| k.strip_prefix(&self.prefix).map(str::to_owned))
            .collect();
        names.sort();
        names
    }
}
