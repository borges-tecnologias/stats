//! Parar (■) e matar (☠) processos e serviços.

use std::process::Command;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::larga;
use crate::sistema::{self, Alca};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Acao {
    Matar,
    Parar,
}

/// Código de erro do Win32 ou um dos códigos próprios abaixo. É numérico para
/// atravessar o código de saída do ajudante elevado.
type Codigo = u32;
const PROTEGIDO: Codigo = 0x2000_0001;
const VARIOS_SERVICOS: Codigo = 0x2000_0002;
const SEM_SAIDA_LIMPA: Codigo = 0x2000_0003;
const AINDA_ABERTO: Codigo = 0x2000_0004;
const SERVICO_LENTO: Codigo = 0x2000_0005;

fn explicar(c: Codigo) -> String {
    match c {
        PROTEGIDO => "protegido, derrubaria o Windows".into(),
        VARIOS_SERVICOS => "hospeda vários serviços do Windows".into(),
        SEM_SAIDA_LIMPA => "não tem janela nem console para fechar; use a caveira".into(),
        AINDA_ABERTO => "recebeu o pedido, mas continua aberto".into(),
        SERVICO_LENTO => "o serviço ainda está parando".into(),
        1223 => "permissão de administrador recusada".into(),
        5 => "acesso negado pelo Windows".into(),
        1051 => "outros serviços dependem dele".into(),
        1052 => "este serviço não aceita ser parado".into(),
        _ => {
            let e = windows::core::Error::from_hresult(WIN32_ERROR(c).to_hresult());
            let m = e.message();
            if m.is_empty() { format!("erro {c}") } else { m.trim().trim_end_matches('.').to_string() }
        }
    }
}

fn cod(e: windows::core::Error) -> Codigo {
    WIN32_ERROR::from_error(&e).map_or(e.code().0 as u32, |w| w.0)
}

/// Executa a ação e devolve a mensagem para mostrar no painel.
pub fn executar(acao: Acao, pid: u32, criado: i64, nome: &str) -> String {
    let r = match tentar(acao, pid, criado) {
        Err(5) => elevar(acao, pid, criado), // acesso negado: pede administrador (UAC)
        r => r,
    };
    match (r, acao) {
        (Ok(()), Acao::Matar) => format!("{nome} morto"),
        (Ok(()), Acao::Parar) => format!("{nome} encerrado"),
        (Err(c), _) => format!("Falhou: {}", explicar(c)),
    }
}

fn tentar(acao: Acao, pid: u32, criado: i64) -> Result<(), Codigo> {
    let direito = if acao == Acao::Matar { PROCESS_TERMINATE } else { PROCESS_QUERY_LIMITED_INFORMATION };
    // Com o handle aberto, o Windows não reaproveita o PID; só depois disso
    // confirmamos que ele ainda é o processo que estava na lista.
    let h = unsafe { OpenProcess(direito | PROCESS_SYNCHRONIZE, false, pid) }.map(Alca);
    let Some(p) = sistema::processos().into_iter().find(|p| p.pid == pid && p.criado == criado) else {
        return Ok(()); // já terminou
    };
    let servicos = sistema::servicos().remove(&pid).unwrap_or_default();
    if sistema::protegido(pid, &p.nome, &servicos) {
        return Err(PROTEGIDO);
    }
    if acao == Acao::Parar && !servicos.is_empty() {
        return match servicos.as_slice() {
            [s] => parar_servico(s),
            _ => Err(VARIOS_SERVICOS),
        };
    }
    let h = h.map_err(cod)?;
    unsafe {
        let espera = match acao {
            Acao::Matar => {
                TerminateProcess(h.0, 1).map_err(cod)?;
                3000
            }
            Acao::Parar => {
                if !fechar_janelas(pid)? {
                    ctrl_c(pid)?;
                }
                5000
            }
        };
        if WaitForSingleObject(h.0, espera) == WAIT_OBJECT_0 { Ok(()) } else { Err(AINDA_ABERTO) }
    }
}

// ---------------------------------------------------------------- Janelas

struct Busca {
    pid: u32,
    janelas: Vec<HWND>,
}

unsafe extern "system" fn ao_enumerar(h: HWND, l: LPARAM) -> BOOL {
    let b = &mut *(l.0 as *mut Busca);
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == b.pid && IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).is_err() {
        // A janela de console aparece como sendo do programa, mas fechá-la
        // derrubaria tudo que roda nela. Nesse caso usamos Ctrl+C.
        let mut c = [0u16; 32];
        let n = GetClassNameW(h, &mut c) as usize;
        if String::from_utf16_lossy(&c[..n]) != "ConsoleWindowClass" {
            b.janelas.push(h);
        }
    }
    TRUE
}

/// Pede para as janelas fecharem, como no clique no X. false = não há janelas.
fn fechar_janelas(pid: u32) -> Result<bool, Codigo> {
    let mut b = Busca { pid, janelas: vec![] };
    unsafe {
        let _ = EnumWindows(Some(ao_enumerar), LPARAM(&mut b as *mut _ as isize));
        for h in &b.janelas {
            PostMessageW(Some(*h), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(cod)?;
        }
    }
    Ok(!b.janelas.is_empty())
}

// ---------------------------------------------------------------- Console

/// Envia Ctrl+C por um processo auxiliar, porque é preciso entrar no console do alvo.
fn ctrl_c(pid: u32) -> Result<(), Codigo> {
    let exe = std::env::current_exe().map_err(|_| SEM_SAIDA_LIMPA)?;
    match Command::new(exe).args(["--ctrl-c", &pid.to_string()]).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) if s.code() == Some(5) => Err(5),
        _ => Err(SEM_SAIDA_LIMPA),
    }
}

pub fn ajudante_ctrl_c(pid: u32) -> i32 {
    unsafe {
        let _ = FreeConsole();
        if let Err(e) = AttachConsole(pid) {
            return cod(e) as i32;
        }
        let _ = SetConsoleCtrlHandler(None, true); // não encerrar a si mesmo
        let r = GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0);
        Sleep(100);
        let _ = FreeConsole();
        r.map_or_else(|e| cod(e) as i32, |_| 0)
    }
}

// ---------------------------------------------------------------- Serviços

struct Scm(SC_HANDLE);
impl Drop for Scm {
    fn drop(&mut self) {
        unsafe { let _ = CloseServiceHandle(self.0); }
    }
}

fn parar_servico(nome: &str) -> Result<(), Codigo> {
    unsafe {
        let scm = Scm(OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(cod)?);
        let n = larga(nome);
        let s = Scm(OpenServiceW(scm.0, PCWSTR(n.as_ptr()), SERVICE_STOP | SERVICE_QUERY_STATUS).map_err(cod)?);
        let mut st = SERVICE_STATUS::default();
        match ControlService(s.0, SERVICE_CONTROL_STOP, &mut st).map_err(cod) {
            Ok(()) | Err(1062) => {} // 1062 = já estava parado
            Err(e) => return Err(e),
        }
        for _ in 0..50 {
            QueryServiceStatus(s.0, &mut st).map_err(cod)?;
            if st.dwCurrentState == SERVICE_STOPPED {
                return Ok(());
            }
            Sleep(200);
        }
        Err(SERVICO_LENTO)
    }
}

// ---------------------------------------------------------------- Elevação

/// Repete a ação em uma cópia elevada do programa; o Windows mostra o UAC.
fn elevar(acao: Acao, pid: u32, criado: i64) -> Result<(), Codigo> {
    let exe = larga(&std::env::current_exe().map_err(|_| 5u32)?.to_string_lossy());
    let args = larga(&format!("--acao {} {pid} {criado}", if acao == Acao::Matar { "matar" } else { "parar" }));
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let mut i = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        let r = ShellExecuteExW(&mut i).map_err(cod);
        if com {
            CoUninitialize();
        }
        r?;
        if i.hProcess.is_invalid() {
            return Err(5);
        }
        let h = Alca(i.hProcess);
        WaitForSingleObject(h.0, 30_000);
        let mut c = 0;
        GetExitCodeProcess(h.0, &mut c).map_err(cod)?;
        match c {
            0 => Ok(()),
            259 => Err(AINDA_ABERTO),
            c => Err(c),
        }
    }
}

/// Ponto de entrada da cópia elevada: `--acao matar|parar <pid> <criado>`.
pub fn ajudante_elevado(args: &[String]) -> i32 {
    let acao = match args.first().map(String::as_str) {
        Some("matar") => Acao::Matar,
        Some("parar") => Acao::Parar,
        _ => return 87,
    };
    match (args.get(1).and_then(|p| p.parse().ok()), args.get(2).and_then(|c| c.parse().ok())) {
        (Some(pid), Some(criado)) => tentar(acao, pid, criado).map_or_else(|c| c as i32, |_| 0),
        _ => 87,
    }
}
