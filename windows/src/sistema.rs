//! CPU, RAM, processos e serviços do Windows.

use std::collections::HashMap;
use std::ffi::c_void;
use std::time::Instant;

use windows::core::PWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::CommandLineToArgvW;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(classe: i32, buf: *mut c_void, tam: u32, usado: *mut u32) -> i32;
    fn NtQueryInformationProcess(h: HANDLE, classe: i32, buf: *mut c_void, tam: u32, usado: *mut u32) -> i32;
}

/// HANDLE fechado automaticamente.
pub struct Alca(pub HANDLE);
impl Drop for Alca {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.0); }
    }
}

// ---------------------------------------------------------------- CPU e RAM

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

#[derive(Default)]
pub struct Cpu {
    ocioso: u64,
    total: u64,
}

impl Cpu {
    /// Uso médio de todos os núcleos (0 a 1) desde a leitura anterior.
    pub fn ler(&mut self) -> f32 {
        let (mut i, mut k, mut u) = Default::default();
        if unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) }.is_err() {
            return 0.0;
        }
        let (ocioso, total) = (ft(i), ft(k) + ft(u)); // o tempo de kernel já inclui o ocioso
        let (di, dt) = (ocioso.wrapping_sub(self.ocioso), total.wrapping_sub(self.total));
        let primeira = self.total == 0;
        (self.ocioso, self.total) = (ocioso, total);
        if primeira || dt == 0 { 0.0 } else { (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0) }
    }
}

/// (usada, total) em bytes.
pub fn ram() -> (u64, u64) {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    match unsafe { GlobalMemoryStatusEx(&mut m) } {
        Ok(()) => (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys),
        Err(_) => (0, 0),
    }
}

// ---------------------------------------------------------------- Processos

#[repr(C)]
struct InfoProcesso {
    proximo: u32,
    threads: u32,
    ws_privado: i64,
    _falhas: u32,
    _pico_threads: u32,
    _ciclos: u64,
    criado: i64,
    t_usuario: i64,
    t_kernel: i64,
    nome: UNICODE_STRING,
    _prioridade: i32,
    pid: usize,
    _pai: usize,
    _handles: u32,
    _sessao: u32,
    _chave: usize,
    _pico_virtual: usize,
    _virtual: usize,
    _page_faults: u32,
    _pico_ws: usize,
    ws: usize,
}

#[derive(Clone, Debug)]
pub struct Processo {
    pub pid: u32,
    /// Instante de criação: junto com o PID, identifica o processo sem ambiguidade.
    pub criado: i64,
    pub nome: String,
    pub mem: u64,
    tempo: i64,
}

unsafe fn texto(u: &UNICODE_STRING) -> String {
    if u.Buffer.is_null() || u.Length == 0 {
        return String::new();
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(u.Buffer.0, u.Length as usize / 2))
}

/// Todos os processos, inclusive os do sistema, sem precisar de administrador.
pub fn processos() -> Vec<Processo> {
    // u64 garante o alinhamento exigido pela estrutura.
    let mut buf: Vec<u64> = vec![0; 64 * 1024];
    unsafe {
        loop {
            let mut usado = 0;
            let tam = (buf.len() * 8) as u32;
            let st = NtQuerySystemInformation(5, buf.as_mut_ptr().cast(), tam, &mut usado);
            if st as u32 == 0xC000_0004 {
                let novo = buf.len().max(usado as usize / 8) + 16 * 1024;
                buf.resize(novo, 0);
                continue;
            }
            if st < 0 {
                return vec![];
            }
            break;
        }
        let mut lista = vec![];
        let mut p = buf.as_ptr().cast::<u8>();
        loop {
            let i = std::ptr::read_unaligned(p.cast::<InfoProcesso>());
            if i.pid != 0 {
                let nome = texto(&i.nome);
                lista.push(Processo {
                    pid: i.pid as u32,
                    criado: i.criado,
                    nome: if nome.is_empty() { "?".into() } else { nome },
                    // Conjunto de trabalho privado: o mesmo número do Gerenciador de Tarefas.
                    mem: if i.ws_privado > 0 { i.ws_privado as u64 } else { i.ws as u64 },
                    tempo: i.t_usuario + i.t_kernel,
                });
            }
            if i.proximo == 0 {
                break;
            }
            p = p.add(i.proximo as usize);
        }
        lista
    }
}

/// Calcula o uso de CPU por processo entre duas leituras.
#[derive(Default)]
pub struct MedidorCpu {
    antes: HashMap<(u32, i64), i64>,
    quando: Option<Instant>,
}

impl MedidorCpu {
    pub fn medir(&mut self, lista: &[Processo]) -> HashMap<u32, f32> {
        let agora = Instant::now();
        let nucleos = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1) as f64;
        let dt = self.quando.map_or(0.0, |q| (agora - q).as_secs_f64()) * 1e7 * nucleos;
        let r = lista
            .iter()
            .map(|p| {
                let pct = match self.antes.get(&(p.pid, p.criado)) {
                    Some(a) if dt > 0.0 => ((p.tempo - a).max(0) as f64 / dt * 100.0).min(100.0),
                    _ => 0.0,
                };
                (p.pid, pct as f32)
            })
            .collect();
        self.antes = lista.iter().map(|p| ((p.pid, p.criado), p.tempo)).collect();
        self.quando = Some(agora);
        r
    }
}

/// Nome para exibir: em interpretadores, inclui o script ("python.exe · servidor.py").
pub fn nome_exibicao(pid: u32, nome: &str) -> String {
    const INTERPRETES: [&str; 7] = ["python", "node", "java", "ruby", "perl", "php", "pwsh"];
    let n = nome.to_lowercase();
    if INTERPRETES.iter().any(|i| n.starts_with(i)) {
        if let Some(s) = linha_comando(pid).and_then(|a| script(&a)) {
            return format!("{nome} · {s}");
        }
    }
    nome.to_string()
}

fn script(args: &[String]) -> Option<String> {
    let s = args.iter().skip(1).find(|a| !a.starts_with('-') && !a.is_empty())?;
    s.rsplit(['\\', '/']).next().map(str::to_string)
}

fn linha_comando(pid: u32) -> Option<Vec<String>> {
    unsafe {
        let h = Alca(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut buf = vec![0u64; 8 * 1024 + 64];
        let mut usado = 0;
        // 60 = ProcessCommandLineInformation
        if NtQueryInformationProcess(h.0, 60, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut usado) < 0 {
            return None;
        }
        let linha = crate::larga(&texto(&*buf.as_ptr().cast::<UNICODE_STRING>()));
        if linha.len() < 2 {
            return None;
        }
        let mut n = 0;
        let v = CommandLineToArgvW(windows::core::PCWSTR(linha.as_ptr()), &mut n);
        if v.is_null() {
            return None;
        }
        let r = (0..n as usize).map(|i| (*v.add(i)).to_string().unwrap_or_default()).collect();
        let _ = LocalFree(Some(HLOCAL(v.cast())));
        Some(r)
    }
}

// ---------------------------------------------------------------- Serviços

/// Serviços em execução, agrupados pelo PID que os hospeda.
pub fn servicos() -> HashMap<u32, Vec<String>> {
    let mut mapa: HashMap<u32, Vec<String>> = HashMap::new();
    unsafe {
        let Ok(scm) = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) else { return mapa };
        let mut buf = vec![0u64; 32 * 1024]; // 256 KB, o máximo aceito pela API
        let mut retomar = 0u32;
        loop {
            let (mut falta, mut n) = (0, 0);
            let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
            let r = EnumServicesStatusExW(
                scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE,
                Some(bytes), &mut falta, &mut n, Some(&mut retomar), None,
            );
            let itens = std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), n as usize);
            for s in itens {
                let pid = s.ServiceStatusProcess.dwProcessId;
                if pid != 0 {
                    mapa.entry(pid).or_default().push(PWSTR(s.lpServiceName.0).to_string().unwrap_or_default());
                }
            }
            if r.is_ok() || n == 0 || retomar == 0 {
                break;
            }
        }
        let _ = CloseServiceHandle(scm);
    }
    mapa
}

// ---------------------------------------------------------------- Proteção

/// Processos cuja morte derruba o Windows ou a sessão gráfica.
const PROTEGIDOS: [&str; 19] = [
    "system", "registry", "secure system", "memory compression", "memcompression",
    "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe",
    "lsaiso.exe", "dwm.exe", "fontdrvhost.exe", "sihost.exe", "explorer.exe",
    "logonui.exe", "vmmem", "ntoskrnl.exe",
];

/// Serviços sem os quais o Windows reinicia ou fica inutilizável.
const SERVICOS_PROTEGIDOS: [&str; 18] = [
    "rpcss", "rpceptmapper", "dcomlaunch", "lsm", "samss", "brokerinfrastructure",
    "systemeventsbroker", "plugplay", "power", "profsvc", "gpsvc", "bfe", "mpssvc",
    "eventlog", "coremessagingregistrar", "usermanager", "staterepository", "schedule",
];

pub fn protegido(pid: u32, nome: &str, servicos: &[String]) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return true;
    }
    if PROTEGIDOS.contains(&nome.to_lowercase().as_str())
        || servicos.iter().any(|s| {
            let s = s.to_lowercase();
            // Serviços por usuário têm sufixo aleatório: "Nome_1a2b3c".
            SERVICOS_PROTEGIDOS.contains(&s.split('_').next().unwrap_or(&s))
        })
    {
        return true;
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let h = Alca(h);
        // 29 = ProcessBreakOnTermination: encerrar um destes causa tela azul.
        let mut critico = 0u32;
        NtQueryInformationProcess(h.0, 29, (&mut critico as *mut u32).cast(), 4, &mut 0) >= 0 && critico != 0
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn protege_essenciais() {
        assert!(protegido(4, "System", &[]));
        assert!(protegido(999_999, "LSASS.exe", &[]));
        assert!(protegido(999_999, "svchost.exe", &["RpcSs".into()]));
        assert!(!protegido(999_999, "llama-server.exe", &[]));
        assert!(!protegido(999_999, "svchost.exe", &["Spooler".into()]));
    }
    #[test]
    fn acha_script() {
        let a = |s: &[&str]| script(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(a(&["python", "-u", r"C:\x\srv.py", "a"]).as_deref(), Some("srv.py"));
        assert_eq!(a(&["python"]), None);
    }
    #[test]
    fn lista_o_proprio_processo() {
        let p = processos().into_iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(p.mem > 0 && p.criado > 0 && p.nome.ends_with(".exe"));
    }
}
