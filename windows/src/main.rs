//! Stats Overlay para Windows 11 — monitor flutuante de CPU, RAM, GPU e VRAM.
#![windows_subsystem = "windows"]

mod acoes;
mod config;
mod gpu;
mod janela;
mod sistema;
mod tela;

pub const APP: &str = "Stats Overlay";
pub const VERSAO: &str = env!("CARGO_PKG_VERSION");

/// Texto em UTF-16 terminado em zero, como o Win32 espera.
pub fn larga(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--acao") => std::process::exit(acoes::ajudante_elevado(&args[1..])),
        Some("--ctrl-c") => {
            let pid = args.get(1).and_then(|p| p.parse().ok());
            std::process::exit(pid.map_or(87, acoes::ajudante_ctrl_c))
        }
        Some("--diagnostico") => diagnostico(args.get(1).map_or("stats-diagnostico.txt", String::as_str)),
        _ => janela::rodar(),
    }
}

/// Grava em um arquivo tudo que o programa consegue ler nesta máquina.
fn diagnostico(arquivo: &str) {
    use std::fmt::Write;
    let espera = || std::thread::sleep(std::time::Duration::from_secs(1));
    let mut s = format!("{APP} {VERSAO}\n");
    let (mut cpu, mut medidor) = (sistema::Cpu::default(), sistema::MedidorCpu::default());
    let (mut g, pg) = (gpu::LeitorGpu::novo(), gpu::ProcessosGpu::novo());
    cpu.ler();
    g.ler();
    medidor.medir(&sistema::processos());
    espera();
    let procs = sistema::processos();
    let uso = medidor.medir(&procs);
    let _ = writeln!(s, "CPU: {:.1}%\nRAM: {:?}\n{}", cpu.ler() * 100.0, sistema::ram(), g.descricao());
    let _ = writeln!(s, "Leitura da GPU: {:?}\nContadores por processo: {}", g.ler(), pg.disponivel());
    let servicos = sistema::servicos();
    let na_gpu = pg.ler();
    let _ = writeln!(s, "Processos: {} | hospedando serviços: {}\n", procs.len(), servicos.len());
    for p in &procs {
        let sv = servicos.get(&p.pid).cloned().unwrap_or_default();
        let _ = writeln!(
            s, "{:>7} {:<34} {:>8} cpu {:>5.1}% gpu {:?} serviços {:?}{}",
            p.pid, sistema::nome_exibicao(p.pid, &p.nome), janela::fmt_bytes(p.mem), uso[&p.pid],
            na_gpu.get(&p.pid), sv, if sistema::protegido(p.pid, &p.nome, &sv) { " [protegido]" } else { "" },
        );
    }
    let _ = std::fs::write(arquivo, s);
}
