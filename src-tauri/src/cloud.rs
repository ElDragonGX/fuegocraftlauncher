//! Conexión con el backend en la nube (Cloudflare Worker "fuegocraftlauncher" + D1).
const API_BASE: &str = "https://fuegocraftlauncher.contactoeldragongx.workers.dev";

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Deserialize, Serialize, Clone)]
pub struct ModStatus {
    pub on: u8,
    pub p: u32,
    pub max: u32,
    pub ms: u32,
    pub v: String,
    #[serde(default)] pub pk: u32,
    #[serde(default)] pub rc: u32,
    #[serde(default)] pub up: f32,
    #[serde(default)] pub h: Vec<u32>,
    #[serde(default)] pub who: Vec<String>,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(8)).build().expect("no se pudo crear el cliente HTTP")
}

#[tauri::command]
pub async fn cloud_status() -> Result<HashMap<String, ModStatus>, String> {
    client().get(format!("{API_BASE}/status")).send().await
        .map_err(|e| format!("No se pudo conectar con la nube: {e}"))?
        .error_for_status().map_err(|e| format!("La nube respondió con un error: {e}"))?
        .json::<HashMap<String, ModStatus>>().await
        .map_err(|e| format!("Respuesta inesperada de la nube: {e}"))
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Creator { pub name: String, pub platform: String, pub live: bool, pub title: String, pub url: String }

#[tauri::command]
pub async fn cloud_creators() -> Result<Vec<Creator>, String> {
    client().get(format!("{API_BASE}/creators")).send().await
        .map_err(|e| format!("No se pudo conectar con la nube: {e}"))?
        .error_for_status().map_err(|e| format!("La nube respondió con un error: {e}"))?
        .json::<Vec<Creator>>().await
        .map_err(|e| format!("Respuesta inesperada de la nube: {e}"))
}
