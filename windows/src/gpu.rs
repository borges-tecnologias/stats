//! GPU: NVML para placas NVIDIA e contadores do Windows (os mesmos do
//! Gerenciador de Tarefas) para as demais marcas e para a lista de processos.

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};

use windows::core::{s, w, PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Performance::*;

#[derive(Clone, Default, Debug)]
pub struct Leitura {
    pub uso: f32, // 0 a 1
    pub usada: u64,
    pub total: u64,
    pub temp: Option<u32>,
}

// ---------------------------------------------------------------- Adaptador

#[derive(Clone, Debug)]
pub struct Adaptador {
    pub nome: String,
    luid: String, // como aparece nos contadores: luid_0x00000000_0x0000d0f5
    total: u64,
    /// GPU integrada: usa a memória compartilhada, não uma VRAM própria.
    integrada: bool,
    nvidia: bool,
}

fn adaptador() -> Option<Adaptador> {
    let mut melhor: Option<Adaptador> = None;
    unsafe {
        let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for i in 0.. {
            let Ok(a) = f.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == 0x1414 {
                continue; // renderizador por software da Microsoft
            }
            let integrada = d.DedicatedVideoMemory < 600 << 20;
            let fim = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            let novo = Adaptador {
                nome: String::from_utf16_lossy(&d.Description[..fim]).trim().to_string(),
                luid: format!("luid_0x{:08x}_0x{:08x}", d.AdapterLuid.HighPart, d.AdapterLuid.LowPart),
                total: if integrada { d.SharedSystemMemory } else { d.DedicatedVideoMemory } as u64,
                integrada,
                nvidia: d.VendorId == 0x10DE,
            };
            let nota = |a: &Adaptador| (!a.integrada, a.total);
            if melhor.as_ref().is_none_or(|m| nota(&novo) > nota(m)) {
                melhor = Some(novo);
            }
        }
    }
    melhor
}

// ---------------------------------------------------------------- NVML

type Disp = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Util { gpu: u32, mem: u32 }

#[repr(C)]
#[derive(Default)]
struct Mem { total: u64, livre: u64, usada: u64 }

struct Nvml {
    disp: Disp,
    nome: String,
    f_util: unsafe extern "C" fn(Disp, *mut Util) -> i32,
    f_mem: unsafe extern "C" fn(Disp, *mut Mem) -> i32,
    f_temp: unsafe extern "C" fn(Disp, i32, *mut u32) -> i32,
}

/// Busca uma função da DLL já com o tipo certo.
unsafe fn func<T: Copy>(m: HMODULE, nome: PCSTR) -> Option<T> {
    debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<usize>());
    let p = GetProcAddress(m, nome)?;
    Some(std::mem::transmute_copy(&p))
}

impl Nvml {
    fn abrir() -> Option<Self> {
        unsafe {
            let m = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let init: unsafe extern "C" fn() -> i32 = func(m, s!("nvmlInit_v2"))?;
            let contar: unsafe extern "C" fn(*mut u32) -> i32 = func(m, s!("nvmlDeviceGetCount_v2"))?;
            let pegar: unsafe extern "C" fn(u32, *mut Disp) -> i32 = func(m, s!("nvmlDeviceGetHandleByIndex_v2"))?;
            let f_nome: unsafe extern "C" fn(Disp, *mut c_char, u32) -> i32 = func(m, s!("nvmlDeviceGetName"))?;
            let f_util = func(m, s!("nvmlDeviceGetUtilizationRates"))?;
            let f_mem: unsafe extern "C" fn(Disp, *mut Mem) -> i32 = func(m, s!("nvmlDeviceGetMemoryInfo"))?;
            let f_temp = func(m, s!("nvmlDeviceGetTemperature"))?;
            if init() != 0 {
                return None;
            }
            let mut n = 0;
            if contar(&mut n) != 0 {
                return None;
            }
            // Com mais de uma placa, fica com a de maior VRAM.
            let (_, disp) = (0..n)
                .filter_map(|i| {
                    let (mut d, mut mem) = (std::ptr::null_mut(), Mem::default());
                    (pegar(i, &mut d) == 0 && f_mem(d, &mut mem) == 0).then_some((mem.total, d))
                })
                .max_by_key(|x| x.0)?;
            let mut b = [0 as c_char; 96];
            let nome = if f_nome(disp, b.as_mut_ptr(), 95) == 0 {
                CStr::from_ptr(b.as_ptr()).to_string_lossy().into_owned()
            } else {
                "NVIDIA".into()
            };
            Some(Nvml { disp, nome, f_util, f_mem, f_temp })
        }
    }

    fn ler(&self) -> Option<Leitura> {
        unsafe {
            let (mut u, mut m, mut t) = (Util::default(), Mem::default(), 0);
            if (self.f_util)(self.disp, &mut u) != 0 || (self.f_mem)(self.disp, &mut m) != 0 {
                return None;
            }
            let temp = ((self.f_temp)(self.disp, 0, &mut t) == 0).then_some(t);
            Some(Leitura { uso: (u.gpu as f32 / 100.0).min(1.0), usada: m.usada, total: m.total, temp })
        }
    }
}

// ---------------------------------------------------------------- PDH

struct Pdh {
    consulta: PDH_HQUERY,
    motor: Option<PDH_HCOUNTER>,
    memoria: Option<PDH_HCOUNTER>,
}

impl Pdh {
    fn abrir(caminho_memoria: PCWSTR) -> Option<Self> {
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut q) != 0 {
                return None;
            }
            // Nomes em inglês: funcionam também no Windows em português.
            let add = |c: PCWSTR| {
                let mut h = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(q, c, 0, &mut h) == 0).then_some(h)
            };
            let p = Pdh {
                consulta: q,
                motor: add(w!("\\GPU Engine(*)\\Utilization Percentage")),
                memoria: add(caminho_memoria),
            };
            PdhCollectQueryData(q);
            Some(p)
        }
    }

    fn coletar(&self) {
        unsafe { PdhCollectQueryData(self.consulta); }
    }

    fn valores(c: Option<PDH_HCOUNTER>) -> Vec<(String, f64)> {
        let Some(c) = c else { return vec![] };
        unsafe {
            // 0x8000 = PDH_FMT_NOCAP100: não corta em 100%
            for _ in 0..4 {
                let (mut tam, mut n) = (0u32, 0u32);
                let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
                if PdhGetFormattedCounterArrayW(c, fmt, &mut tam, &mut n, None) != PDH_MORE_DATA {
                    return vec![];
                }
                let mut buf = vec![0u64; tam as usize / 8 + 1];
                let itens = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                match PdhGetFormattedCounterArrayW(c, fmt, &mut tam, &mut n, Some(itens)) {
                    0 => {
                        return std::slice::from_raw_parts(itens, n as usize)
                            .iter()
                            .filter(|i| i.FmtValue.CStatus <= 1) // dado válido ou novo
                            .map(|i| {
                                let nome = i.szName.to_string().unwrap_or_default().to_lowercase();
                                (nome, i.FmtValue.Anonymous.doubleValue)
                            })
                            .collect();
                    }
                    PDH_MORE_DATA => continue, // surgiram processos entre as duas chamadas
                    _ => return vec![],
                }
            }
        }
        vec![]
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.consulta); }
    }
}

fn pid_da_instancia(s: &str) -> Option<u32> {
    s.strip_prefix("pid_")?.split('_').next()?.parse().ok()
}

fn motor_da_instancia(s: &str) -> &str {
    s.split_once("engtype_").map_or("", |x| x.1)
}

/// Uso da GPU como no Gerenciador de Tarefas: soma os processos em cada motor
/// (3D, cópia, vídeo…) e mostra o motor mais ocupado.
fn uso_total(motores: &[(String, f64)], luid: &str) -> f32 {
    let mut soma: HashMap<&str, f64> = HashMap::new();
    for (n, v) in motores.iter().filter(|(n, _)| n.contains(luid)) {
        // "luid_…_eng_3_engtype_3d" identifica um motor físico
        *soma.entry(n.split_once("luid_").map_or("", |x| x.1)).or_default() += v;
    }
    (soma.values().fold(0.0, |a: f64, b| a.max(*b)) / 100.0).clamp(0.0, 1.0) as f32
}

// ---------------------------------------------------------------- Leitores

pub struct LeitorGpu {
    nvml: Option<Nvml>,
    adaptador: Option<Adaptador>,
    pdh: Option<Pdh>,
    falhas: u32,
}

impl LeitorGpu {
    pub fn novo() -> Self {
        let mut l = LeitorGpu { nvml: Nvml::abrir(), adaptador: adaptador(), pdh: None, falhas: 0 };
        l.preparar_pdh();
        l
    }

    fn preparar_pdh(&mut self) {
        if self.nvml.is_none() {
            self.pdh = self.adaptador.as_ref().and_then(|a| {
                Pdh::abrir(if a.integrada {
                    w!("\\GPU Adapter Memory(*)\\Shared Usage")
                } else {
                    w!("\\GPU Adapter Memory(*)\\Dedicated Usage")
                })
            });
        }
    }

    pub fn nome(&self) -> Option<String> {
        self.nvml.as_ref().map(|n| n.nome.clone()).or_else(|| Some(self.adaptador.as_ref()?.nome.clone()))
    }

    pub fn ler(&mut self) -> Option<Leitura> {
        if let Some(n) = &self.nvml {
            let l = n.ler();
            // Atualização ou reinício do driver invalida a sessão: reabre após 5 falhas.
            self.falhas = if l.is_some() { 0 } else { self.falhas + 1 };
            if self.falhas >= 5 {
                self.falhas = 0;
                self.nvml = Nvml::abrir();
                self.adaptador = adaptador();
                self.preparar_pdh();
            }
            return l;
        }
        let (a, p) = (self.adaptador.as_ref()?, self.pdh.as_ref()?);
        p.motor?;
        p.coletar();
        let usada: f64 = Pdh::valores(p.memoria).iter().filter(|(n, _)| n.contains(&a.luid)).map(|x| x.1).sum();
        Some(Leitura {
            uso: uso_total(&Pdh::valores(p.motor), &a.luid),
            usada: usada as u64,
            total: a.total,
            temp: None,
        })
    }

    pub fn descricao(&self) -> String {
        format!("NVML: {}\nAdaptador: {:?}", self.nvml.as_ref().map_or("não", |n| &n.nome), self.adaptador)
    }
}

#[derive(Clone, Default, Debug)]
pub struct UsoProcesso {
    pub mem: u64,
    pub uso: f32, // em %
    pub compute: bool,
    pub grafico: bool,
}

/// Uso de GPU e VRAM por processo.
pub struct ProcessosGpu {
    luid: String,
    pdh: Option<Pdh>,
}

impl ProcessosGpu {
    pub fn novo() -> Self {
        let a = adaptador();
        ProcessosGpu {
            pdh: a.as_ref().and_then(|a| {
                Pdh::abrir(if a.integrada && !a.nvidia {
                    w!("\\GPU Process Memory(*)\\Shared Usage")
                } else {
                    w!("\\GPU Process Memory(*)\\Dedicated Usage")
                })
            }),
            luid: a.map(|a| a.luid).unwrap_or_default(),
        }
    }

    pub fn disponivel(&self) -> bool {
        self.pdh.as_ref().is_some_and(|p| p.memoria.is_some())
    }

    pub fn coletar(&self) {
        if let Some(p) = &self.pdh {
            p.coletar();
        }
    }

    pub fn ler(&self) -> HashMap<u32, UsoProcesso> {
        self.coletar();
        match &self.pdh {
            Some(p) => agrupar(&Pdh::valores(p.memoria), &Pdh::valores(p.motor), &self.luid),
            None => HashMap::new(),
        }
    }
}

fn agrupar(mem: &[(String, f64)], motores: &[(String, f64)], luid: &str) -> HashMap<u32, UsoProcesso> {
    let mut r: HashMap<u32, UsoProcesso> = HashMap::new();
    for (n, v) in mem.iter().filter(|(n, _)| n.contains(luid)) {
        if let Some(pid) = pid_da_instancia(n) {
            r.entry(pid).or_default().mem += *v as u64;
        }
    }
    for (n, v) in motores.iter().filter(|(n, _)| n.contains(luid)) {
        let Some(pid) = pid_da_instancia(n) else { continue };
        let motor = motor_da_instancia(n);
        let u = r.entry(pid).or_default();
        u.uso = u.uso.max(*v as f32).min(100.0);
        if *v > 0.05 {
            u.compute |= motor.contains("compute") || motor.contains("cuda");
            u.grafico |= motor.contains("3d") || motor.contains("graphics");
        }
    }
    r.retain(|_, u| u.mem > 0 || u.uso > 0.05);
    r
}

#[cfg(test)]
mod testes {
    use super::*;
    const L: &str = "luid_0x00000000_0x0000d0f5";

    #[test]
    fn soma_por_motor_e_ignora_outra_gpu() {
        let v = |s: &str, x| (s.to_string(), x);
        let m = [
            v("pid_10_luid_0x00000000_0x0000d0f5_phys_0_eng_0_engtype_3d", 30.0),
            v("pid_20_luid_0x00000000_0x0000d0f5_phys_0_eng_0_engtype_3d", 25.0),
            v("pid_20_luid_0x00000000_0x0000d0f5_phys_0_eng_4_engtype_compute_0", 40.0),
            v("pid_10_luid_0x00000000_0x0000aaaa_phys_0_eng_0_engtype_3d", 99.0),
        ];
        assert!((uso_total(&m, L) - 0.55).abs() < 1e-6);
        let mem = [
            v("pid_20_luid_0x00000000_0x0000d0f5_phys_0", 1024.0),
            v("pid_30_luid_0x00000000_0x0000d0f5_phys_0", 0.0),
        ];
        let r = agrupar(&mem, &m, L);
        assert_eq!(r.len(), 2);
        assert!(r[&20].mem == 1024 && r[&20].compute && r[&20].grafico && r[&20].uso == 40.0);
        assert!(r[&10].uso == 30.0 && !r[&10].compute);
    }
}
