//! Configurações em %APPDATA%\stats-overlay\config.json e início automático.

use std::path::PathBuf;

use serde_json::{json, Value};
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::*;

use crate::{larga, APP};

#[derive(Clone, PartialEq)]
pub struct Config {
    pub pos: Option<(i32, i32)>,
    pub opacidade: f32,
    pub aba_sistema: bool,
    pub claro: bool,
}

fn arquivo() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("stats-overlay").join("config.json"))
}

impl Config {
    pub fn carregar() -> Self {
        let v: Value = arquivo()
            .and_then(|a| std::fs::read_to_string(a).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null);
        Self::de_json(&v)
    }

    fn de_json(v: &Value) -> Self {
        let n = |k: &str| v[k].as_i64().and_then(|n| i32::try_from(n).ok());
        Config {
            pos: n("x").zip(n("y")),
            opacidade: (v["opacity"].as_f64().unwrap_or(0.82) as f32).clamp(0.30, 1.0),
            aba_sistema: v["tab"] == "sys",
            claro: v["theme"] == "light",
        }
    }

    pub fn salvar(&self) {
        let Some(a) = arquivo() else { return };
        let v = json!({
            "x": self.pos.map(|p| p.0),
            "y": self.pos.map(|p| p.1),
            "opacity": (self.opacidade as f64 * 100.0).round() / 100.0,
            "tab": if self.aba_sistema { "sys" } else { "gpu" },
            "theme": if self.claro { "light" } else { "dark" },
        });
        if let Some(d) = a.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(a, serde_json::to_string_pretty(&v).unwrap_or_default());
    }
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

fn comando_atual() -> Option<String> {
    Some(format!("\"{}\"", std::env::current_exe().ok()?.display()))
}

fn comando_gravado() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut n = std::mem::size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, RUN, PCWSTR(larga(APP).as_ptr()), RRF_RT_REG_SZ,
            None, Some(buf.as_mut_ptr().cast()), Some(&mut n),
        )
    };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1)]))
}

pub fn inicia_com_windows() -> bool {
    comando_gravado().is_some()
}

pub fn definir_inicio(ligar: bool) -> bool {
    unsafe {
        let nome = larga(APP);
        if ligar {
            let Some(c) = comando_atual() else { return false };
            let c = larga(&c);
            RegSetKeyValueW(
                HKEY_CURRENT_USER, RUN, PCWSTR(nome.as_ptr()), REG_SZ.0,
                Some(c.as_ptr().cast()), (c.len() * 2) as u32,
            ).is_ok()
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, PCWSTR(nome.as_ptr())).is_ok()
        }
    }
}

/// Se o .exe mudou de nome ou de pasta, o início automático passa a apontar para ele.
pub fn corrigir_inicio() {
    if let (Some(g), Some(a)) = (comando_gravado(), comando_atual()) {
        if g != a {
            definir_inicio(true);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn json_invalido_vira_padrao() {
        let c = Config::de_json(&Value::Null);
        assert!(c.pos.is_none() && !c.claro && (c.opacidade - 0.82).abs() < 1e-6);
        let c = Config::de_json(&json!({"x": 5, "y": -7, "opacity": 9, "tab": "sys"}));
        assert!(c.pos == Some((5, -7)) && c.opacidade == 1.0 && c.aba_sistema);
    }
}
