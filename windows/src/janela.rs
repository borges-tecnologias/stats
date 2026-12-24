//! A pílula, o painel de processos, o menu e o ícone da bandeja.

use std::cell::RefCell;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::acoes::{self, Acao};
use crate::config::{self, Config};
use crate::gpu::{Leitura, LeitorGpu, ProcessosGpu};
use crate::sistema;
use crate::tela::{Cor, Fonte, Lado, Ret, Tela};
use crate::{larga, APP, VERSAO};

const MS_LEITURA: u64 = 1500;
const MS_PROCESSOS: u32 = 2500;
const MS_CONFIRMAR: u32 = 3000;
const MS_AVISO: u32 = 4000;
const MAX_SISTEMA: usize = 25;
const MAX_GPU: usize = 40;

// Medidas em DIP (pixels a 100%).
const COLUNAS: [(&str, f32); 4] = [("CPU", 86.0), ("RAM", 116.0), ("GPU", 86.0), ("VRAM", 122.0)];
const VAO: f32 = 25.0; // entre colunas, com o separador no meio
const LARGURA: f32 = 14.0 + 86.0 + 116.0 + 86.0 + 122.0 + 3.0 * VAO + 10.0 + 34.0 + 7.0;
const ALT_PILULA: f32 = 42.0;
const VAO_PAINEL: f32 = 6.0;
const ALT_PAINEL: f32 = 330.0;
const LISTA: Ret = Ret::novo(10.0, 42.0, LARGURA - 20.0, 258.0); // relativo ao painel
const ALT_LINHA: f32 = 36.0;
const RAIO: f32 = 14.0;

const CLASSE: PCWSTR = w!("StatsOverlayJanela");
const WM_EVENTO: u32 = WM_APP + 1;
const WM_BANDEJA: u32 = WM_APP + 2;
const WM_REAPARECER: u32 = WM_APP + 3;

const T_ANIMAR: usize = 1;
const T_PROCESSOS: usize = 2;
const T_SALVAR: usize = 3;
const T_ARMADO: usize = 4;
const T_AVISO: usize = 5;

/// O que as threads de leitura entregam à janela.
enum Evento {
    Leituras { cpu: f32, ram: (u64, u64), gpu: Option<Leitura>, nome: Option<String> },
    Processos { sistema: bool, lista: Vec<Linha>, gpu_ok: bool },
    AcaoFeita(String),
}

static EVENTOS: Mutex<Vec<Evento>> = Mutex::new(Vec::new());

fn enviar(hwnd: isize, e: Evento) {
    EVENTOS.lock().unwrap().push(e);
    unsafe { let _ = PostMessageW(Some(HWND(hwnd as _)), WM_EVENTO, WPARAM(0), LPARAM(0)); }
}

#[derive(Clone)]
struct Linha {
    pid: u32,
    criado: i64,
    nome: String,
    meta: String,
    tag: &'static str,
    mem: u64,
    servicos: Vec<String>,
    protegido: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Alvo { Nada, Pilula, Pontos, AbaGpu, AbaSistema, Linha(usize), Botao(usize, Acao), Rolagem }

#[derive(Default)]
struct Metrica { valor: String, sub: String, atual: f32, alvo: f32 }

struct App {
    hwnd: HWND,
    tela: Tela,
    cfg: Config,
    pos: (i32, i32), // canto da pílula, em pixels da tela
    escala: f32,
    metricas: [Metrica; 4],
    nome_gpu: String,
    aberto: bool,
    revelado: f32, // 0 = painel fechado, 1 = aberto
    acima: bool,   // o painel abre para cima quando não cabe embaixo
    pedidos: Sender<bool>,
    ocupado: bool,
    carregando: bool,
    gpu_ok: bool,
    lista: Vec<Linha>,
    rolagem: f32,
    alvo: Alvo,
    armado: Option<(u32, i64, Acao)>,
    aviso: String,
    arrasto: Option<(i32, i32)>,
    arrasto_rolagem: Option<f32>,
    animando: bool,
    visivel: bool,
}

thread_local!(static ESTADO: RefCell<Option<App>> = const { RefCell::new(None) });

/// Acessa o estado. Mensagens reentrantes (o estado já em uso) são ignoradas.
fn com<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    ESTADO.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f)))
}

pub fn fmt_bytes(n: u64) -> String {
    let mut n = n as f64;
    for u in ["B", "K", "M", "G", "T"] {
        if n < 1024.0 || u == "T" {
            return if matches!(u, "G" | "T") { format!("{n:.1}{u}") } else { format!("{n:.0}{u}") };
        }
        n /= 1024.0;
    }
    unreachable!()
}

impl App {
    // ------------------------------------------------------------ cores

    fn tinta(&self, a: f32) -> Cor {
        if self.cfg.claro { (0.07, 0.08, 0.11, (a * 1.25).min(1.0)) } else { (1.0, 1.0, 1.0, a) }
    }

    fn fundo(&self, a: f32) -> Cor {
        if self.cfg.claro { (0.97, 0.975, 0.985, a) } else { (0.071, 0.078, 0.102, a) }
    }

    fn azul(&self) -> Cor {
        if self.cfg.claro { (0.13, 0.39, 0.92, 1.0) } else { (0.54, 0.71, 1.0, 1.0) }
    }
    fn ambar(&self) -> Cor {
        if self.cfg.claro { (0.80, 0.47, 0.02, 1.0) } else { (1.0, 0.77, 0.42, 1.0) }
    }
    fn vermelho(&self) -> Cor {
        if self.cfg.claro { (0.85, 0.16, 0.16, 1.0) } else { (1.0, 0.42, 0.42, 1.0) }
    }

    /// Azul suave → âmbar → vermelho, conforme a carga.
    fn nivel(&self, f: f32) -> Cor {
        if f < 0.6 { self.azul() } else if f < 0.85 { self.ambar() } else { self.vermelho() }
    }

    // ------------------------------------------------------------ geometria

    fn px(&self, v: f32) -> i32 {
        (v * self.escala).round() as i32
    }

    fn extra(&self) -> f32 {
        // Suaviza a abertura do painel.
        let p = 1.0 - (1.0 - self.revelado).powi(3);
        (VAO_PAINEL + ALT_PAINEL) * p
    }

    fn y_pilula(&self) -> f32 {
        if self.acima { self.extra() } else { 0.0 }
    }

    fn y_painel(&self) -> f32 {
        if self.acima { 0.0 } else { ALT_PILULA + VAO_PAINEL }
    }

    fn ret_pontos(&self) -> Ret {
        Ret::novo(LARGURA - 41.0, self.y_pilula() + 8.0, 34.0, 26.0)
    }

    fn ret_aba(&self, i: usize) -> Ret {
        let y = self.y_painel() + 10.0;
        if i == 0 { Ret::novo(10.0, y, 46.0, 24.0) } else { Ret::novo(60.0, y, 80.0, 24.0) }
    }

    fn ret_lista(&self) -> Ret {
        Ret { y: LISTA.y + self.y_painel(), ..LISTA }
    }

    fn ret_linha(&self, i: usize) -> Ret {
        let l = self.ret_lista();
        Ret::novo(l.x, l.y + i as f32 * ALT_LINHA - self.rolagem, l.l - 8.0, ALT_LINHA - 2.0)
    }

    fn ret_botao(&self, i: usize, a: Acao) -> Ret {
        let l = self.ret_linha(i);
        let d = if a == Acao::Matar { 58.0 } else { 29.0 };
        Ret::novo(l.x + l.l - d, l.y + 5.0, 26.0, 24.0)
    }

    fn rolagem_max(&self) -> f32 {
        (self.lista.len() as f32 * ALT_LINHA - LISTA.a).max(0.0)
    }

    /// (retângulo do marcador, curso) da barra de rolagem.
    fn ret_rolagem(&self) -> Option<(Ret, f32)> {
        let max = self.rolagem_max();
        if max <= 0.0 {
            return None;
        }
        let l = self.ret_lista();
        let h = (LISTA.a * LISTA.a / (max + LISTA.a)).max(24.0);
        let curso = LISTA.a - h;
        Some((Ret::novo(l.x + l.l - 4.0, l.y + curso * self.rolagem / max, 4.0, h), curso))
    }

    fn em(&self, x: f32, y: f32) -> Alvo {
        if self.ret_pontos().contem(x, y) {
            return Alvo::Pontos;
        }
        if Ret::novo(0.0, self.y_pilula(), LARGURA, ALT_PILULA).contem(x, y) {
            return Alvo::Pilula;
        }
        if !self.aberto {
            return Alvo::Nada;
        }
        if self.ret_aba(0).contem(x, y) {
            return Alvo::AbaGpu;
        }
        if self.ret_aba(1).contem(x, y) {
            return Alvo::AbaSistema;
        }
        let l = self.ret_lista();
        if l.contem(x, y) {
            if x >= l.x + l.l - 8.0 && self.rolagem_max() > 0.0 {
                return Alvo::Rolagem;
            }
            let i = ((y - l.y + self.rolagem) / ALT_LINHA) as usize;
            if i < self.lista.len() {
                for a in [Acao::Matar, Acao::Parar] {
                    if self.ret_botao(i, a).contem(x, y) {
                        return Alvo::Botao(i, a);
                    }
                }
                return Alvo::Linha(i);
            }
        }
        Alvo::Nada
    }

    // ------------------------------------------------------------ desenho

    fn desenhar(&mut self) {
        let altura = ALT_PILULA + self.extra();
        let tam = (self.px(LARGURA), self.px(altura).max(1));
        if self.tela.iniciar(tam, self.escala).is_err() {
            return;
        }
        self.desenhar_pilula();
        if self.revelado > 0.0 {
            self.desenhar_painel();
        }
        let y = self.pos.1 - if self.acima { tam.1 - self.px(ALT_PILULA) } else { 0 };
        if self.tela.publicar(self.hwnd, (self.pos.0, y)).is_err() {
            // O Direct2D perdeu o destino (troca de driver, por exemplo): recria.
            if let Ok(t) = Tela::nova() {
                self.tela = t;
            }
        }
    }

    fn desenhar_pilula(&self) {
        let (t, y) = (&self.tela, self.y_pilula());
        let r = Ret::novo(0.0, y, LARGURA, ALT_PILULA);
        t.caixa(r, RAIO, self.fundo(self.cfg.opacidade));
        t.borda(r, RAIO, self.tinta(0.08));
        let mut x = 14.0;
        for (i, ((chave, larg), m)) in COLUNAS.iter().zip(&self.metricas).enumerate() {
            if i > 0 {
                t.caixa(Ret::novo(x - VAO / 2.0 - 0.5, y + 10.0, 1.0, ALT_PILULA - 20.0), 0.0, self.tinta(0.07));
            }
            let base = y + 20.0;
            let mut tx = x + t.texto(chave, Fonte::Chave, x, base, 60.0, Lado::Esq, self.tinta(0.45)) + 6.0;
            tx += t.texto(&m.valor, Fonte::Valor, tx, base, 70.0, Lado::Esq, self.tinta(0.92)) + 5.0;
            t.texto(&m.sub, Fonte::Sub, tx, base, 70.0, Lado::Esq, self.tinta(0.45));
            let barra = Ret::novo(x, y + 28.0, *larg, 4.0);
            t.caixa(barra, 2.0, self.tinta(0.08));
            if m.atual > 0.005 {
                let c = self.nivel(m.atual);
                t.caixa(Ret { l: (larg * m.atual).max(4.0), ..barra }, 2.0, (c.0, c.1, c.2, 0.95));
            }
            x += larg + VAO;
        }
        let p = self.ret_pontos();
        let sobre = self.alvo == Alvo::Pontos;
        let c = if self.aberto {
            let a = self.azul();
            t.caixa(p, 9.0, (a.0, a.1, a.2, 0.13));
            a
        } else {
            if sobre {
                t.caixa(p, 9.0, self.tinta(0.07));
            }
            self.tinta(if sobre { 0.9 } else { 0.42 })
        };
        for d in [-6.0, 0.0, 6.0] {
            t.elipse(p.x + p.l / 2.0 + d, p.y + p.a / 2.0, 1.7, 1.7, c);
        }
    }

    fn desenhar_painel(&self) {
        let t = &self.tela;
        let y = self.y_painel();
        let visivel = (self.extra() - VAO_PAINEL).max(0.0);
        if visivel < 2.0 {
            return;
        }
        let r = Ret::novo(0.0, y, LARGURA, visivel);
        let raio = RAIO.min(visivel / 2.0);
        t.caixa(r, raio, self.fundo((self.cfg.opacidade + 0.08).min(1.0)));
        t.borda(r, raio, self.tinta(0.08));
        t.recortar(r);

        for (i, (nome, ativa, alvo)) in [
            ("GPU", !self.cfg.aba_sistema, Alvo::AbaGpu),
            ("Processos", self.cfg.aba_sistema, Alvo::AbaSistema),
        ].into_iter().enumerate() {
            let a = self.ret_aba(i);
            if ativa {
                t.caixa(a, 8.0, self.tinta(0.09));
            }
            let c = self.tinta(if ativa { 1.0 } else if self.alvo == alvo { 0.85 } else { 0.45 });
            t.texto(nome, Fonte::Aba, a.x, a.y + 16.0, a.l, Lado::Centro, c);
        }
        let (msg, c) = if !self.aviso.is_empty() {
            (self.aviso.as_str(), self.ambar())
        } else {
            (if self.cfg.aba_sistema { "" } else { self.nome_gpu.as_str() }, self.tinta(0.38))
        };
        t.texto(msg, Fonte::Meta, 150.0, y + 26.0, LARGURA - 164.0, Lado::Dir, c);

        let l = self.ret_lista();
        if self.lista.is_empty() {
            let m = if self.carregando { "Carregando…" }
                else if self.cfg.aba_sistema { "Sem dados" }
                else if self.gpu_ok { "Nenhum processo usando a GPU" }
                else if self.nome_gpu.is_empty() { "GPU não detectada" }
                else { "O Windows não informou os processos desta GPU" };
            t.texto(m, Fonte::Nome, l.x, l.y + 30.0, l.l, Lado::Centro, self.tinta(0.38));
        }
        t.recortar(l);
        for (i, p) in self.lista.iter().enumerate() {
            let r = self.ret_linha(i);
            if r.y + r.a >= l.y && r.y <= l.y + l.a {
                self.desenhar_linha(i, p, r);
            }
        }
        t.fim_recorte();
        if let Some((b, _)) = self.ret_rolagem() {
            let forte = self.alvo == Alvo::Rolagem || self.arrasto_rolagem.is_some();
            t.caixa(b, 2.0, self.tinta(if forte { 0.35 } else { 0.15 }));
        }

        // Rodapé: explica o que está sob o mouse ou mostra a legenda.
        let (by, c) = (y + ALT_PAINEL - 12.0, self.tinta(0.38));
        match self.dica() {
            Some(d) => { t.texto(&d, Fonte::Meta, 14.0, by, LARGURA - 28.0, Lado::Esq, self.tinta(0.6)); }
            None => {
                let f = self.fundo(1.0);
                t.caveira(20.0, by - 3.5, self.solida(0.38), f);
                let x = 32.0 + t.texto("matar", Fonte::Meta, 32.0, by, 100.0, Lado::Esq, c) + 18.0;
                t.quadrado(x, by - 3.5, self.solida(0.38));
                let x = x + 10.0;
                let x = x + t.texto("parar serviço/processo", Fonte::Meta, x, by, 200.0, Lado::Esq, c) + 14.0;
                t.texto("·  clique 2× para confirmar", Fonte::Meta, x, by, 200.0, Lado::Esq, c);
            }
        }
        t.fim_recorte();
    }

    /// A tinta já misturada ao fundo, para formas sobrepostas.
    fn solida(&self, a: f32) -> Cor {
        let (t, f) = (self.tinta(a), self.fundo(1.0));
        let m = |t: f32, f: f32, a: f32| t * a + f * (1.0 - a);
        (m(t.0, f.0, t.3), m(t.1, f.1, t.3), m(t.2, f.2, t.3), 1.0)
    }

    fn desenhar_linha(&self, i: usize, p: &Linha, r: Ret) {
        let t = &self.tela;
        let sobre = match self.alvo { Alvo::Linha(n) | Alvo::Botao(n, _) => n == i, _ => false };
        if sobre {
            t.caixa(r, 8.0, self.tinta(0.045));
        }
        let larg = r.l - 58.0 - 58.0 - 34.0 - 12.0;
        t.texto(&p.nome, Fonte::Nome, r.x + 6.0, r.y + 14.5, larg, Lado::Esq, self.tinta(0.88));
        t.texto(&p.meta, Fonte::Meta, r.x + 6.0, r.y + 28.0, larg, Lado::Esq, self.tinta(0.40));
        let fim = r.x + r.l - 66.0;
        t.texto(p.tag, Fonte::Tag, fim - 90.0, r.y + 21.0, 30.0, Lado::Dir, self.azul());
        t.texto(&fmt_bytes(p.mem), Fonte::Nome, fim - 56.0, r.y + 21.5, 56.0, Lado::Dir, self.tinta(0.70));

        for a in [Acao::Matar, Acao::Parar] {
            let b = self.ret_botao(i, a);
            let (cx, cy) = (b.x + b.l / 2.0, b.y + b.a / 2.0);
            let forte = if a == Acao::Matar { self.vermelho() } else { self.ambar() };
            let mut furo = self.fundo(1.0);
            let c = if p.protegido {
                self.solida(0.12)
            } else if self.armado == Some((p.pid, p.criado, a)) {
                t.caixa(b, 7.0, forte);
                furo = forte;
                if self.cfg.claro { (1.0, 1.0, 1.0, 1.0) } else { (0.08, 0.08, 0.10, 1.0) }
            } else if self.alvo == Alvo::Botao(i, a) {
                t.caixa(b, 7.0, (forte.0, forte.1, forte.2, 0.14));
                forte
            } else {
                self.solida(0.36)
            };
            if a == Acao::Matar { t.caveira(cx, cy, c, furo) } else { t.quadrado(cx, cy, c) }
        }
    }

    fn dica(&self) -> Option<String> {
        match self.alvo {
            Alvo::Botao(i, a) => {
                let p = self.lista.get(i)?;
                Some(if p.protegido {
                    format!("{} é essencial: encerrar derrubaria o Windows", p.nome)
                } else {
                    match (a, p.servicos.as_slice()) {
                        (Acao::Matar, _) => format!("Matar {} na hora, sem salvar nada", p.nome),
                        (_, []) => format!("Pedir para {} fechar normalmente", p.nome),
                        (_, [s]) => format!("Parar o serviço {s}"),
                        (_, v) => format!("Hospeda {} serviços: {}", v.len(), v.join(", ")),
                    }
                })
            }
            Alvo::Linha(i) => self.lista.get(i).map(|p| match p.servicos.as_slice() {
                [] => p.nome.clone(),
                v => format!("{} · {}", p.nome, v.join(", ")),
            }),
            _ => None,
        }
    }

    // ------------------------------------------------------------ dados

    fn receber(&mut self, e: Evento) {
        match e {
            Evento::Leituras { cpu, ram, gpu, nome } => {
                let frac = |a: u64, b: u64| if b > 0 { a as f32 / b as f32 } else { 0.0 };
                self.metrica(0, format!("{:.0}%", cpu * 100.0), String::new(), cpu);
                self.metrica(1, fmt_bytes(ram.0), format!("/ {}", fmt_bytes(ram.1)), frac(ram.0, ram.1));
                match gpu {
                    Some(g) => {
                        let temp = g.temp.map_or(String::new(), |t| format!("{t}°"));
                        self.metrica(2, format!("{:.0}%", g.uso * 100.0), temp, g.uso);
                        self.metrica(3, fmt_bytes(g.usada), format!("/ {}", fmt_bytes(g.total)), frac(g.usada, g.total));
                    }
                    None => {
                        self.metrica(2, "n/d".into(), String::new(), 0.0);
                        self.metrica(3, "n/d".into(), String::new(), 0.0);
                    }
                }
                self.nome_gpu = nome.unwrap_or_default();
                self.manter_no_topo();
                self.animar();
            }
            Evento::Processos { sistema, lista, gpu_ok } => {
                self.ocupado = false;
                if !self.aberto {
                    return;
                }
                if sistema != self.cfg.aba_sistema {
                    self.pedir_processos(); // trocou de aba durante a leitura
                    return;
                }
                // Não mexer na lista enquanto o usuário confirma uma ação.
                if self.armado.is_some() {
                    return;
                }
                self.carregando = false;
                self.gpu_ok = gpu_ok;
                self.lista = lista;
                self.rolar(0.0);
            }
            Evento::AcaoFeita(m) => {
                self.avisar(m);
                self.pedir_processos();
            }
        }
        self.desenhar();
    }

    fn metrica(&mut self, i: usize, valor: String, sub: String, f: f32) {
        let m = &mut self.metricas[i];
        (m.valor, m.sub, m.alvo) = (valor, sub, f.clamp(0.0, 1.0));
    }

    fn pedir_processos(&mut self) {
        if self.aberto && !self.ocupado && self.armado.is_none() {
            self.ocupado = self.pedidos.send(self.cfg.aba_sistema).is_ok();
        }
    }

    fn avisar(&mut self, m: String) {
        self.aviso = m;
        self.timer(T_AVISO, MS_AVISO);
    }

    // ------------------------------------------------------------ interação

    fn timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.hwnd), id, ms, None); }
    }

    fn parar_timer(&self, id: usize) {
        unsafe { let _ = KillTimer(Some(self.hwnd), id); }
    }

    fn animar(&mut self) {
        if !self.animando {
            self.animando = true;
            self.timer(T_ANIMAR, 16);
        }
    }

    fn passo(&mut self) {
        let mut mexeu = false;
        for m in &mut self.metricas {
            let d = m.alvo - m.atual;
            if d.abs() < 0.002 {
                m.atual = m.alvo;
            } else {
                m.atual += d * 0.18;
                mexeu = true;
            }
        }
        let alvo = if self.aberto { 1.0 } else { 0.0 };
        if self.revelado != alvo {
            let passo = 16.0 / 180.0;
            self.revelado = if self.aberto { (self.revelado + passo).min(1.0) } else { (self.revelado - passo).max(0.0) };
            mexeu = true;
            if self.revelado == 0.0 {
                self.lista.clear();
            }
        }
        if !mexeu {
            self.animando = false;
            self.parar_timer(T_ANIMAR);
        }
        self.desenhar();
    }

    fn alternar_painel(&mut self) {
        self.aberto = !self.aberto;
        self.desarmar();
        if self.aberto {
            self.escolher_lado();
            self.carregando = true;
            self.rolagem = 0.0;
            self.pedir_processos();
            self.timer(T_PROCESSOS, MS_PROCESSOS);
        } else {
            self.parar_timer(T_PROCESSOS);
        }
        self.animar();
    }

    fn trocar_aba(&mut self, sistema: bool) {
        if self.cfg.aba_sistema == sistema {
            return;
        }
        self.cfg.aba_sistema = sistema;
        self.desarmar();
        self.lista.clear();
        self.carregando = true;
        self.rolagem = 0.0;
        self.salvar_depois();
        self.pedir_processos();
        self.desenhar();
    }

    fn rolar(&mut self, d: f32) {
        self.rolagem = (self.rolagem + d).clamp(0.0, self.rolagem_max());
    }

    fn desarmar(&mut self) {
        if self.armado.take().is_some() {
            self.parar_timer(T_ARMADO);
        }
    }

    /// Primeiro clique arma o botão por 3 s; o segundo executa.
    fn clicar_acao(&mut self, i: usize, acao: Acao) {
        let Some(p) = self.lista.get(i).cloned() else { return };
        if p.protegido {
            return;
        }
        let chave = (p.pid, p.criado, acao);
        if self.armado == Some(chave) {
            self.desarmar();
            self.avisar("Executando…".into());
            let hwnd = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                let nome = match p.servicos.as_slice() {
                    [s] if acao == Acao::Parar => format!("Serviço {s}"),
                    _ => p.nome,
                };
                enviar(hwnd, Evento::AcaoFeita(acoes::executar(acao, p.pid, p.criado, &nome)));
            });
        } else {
            self.armado = Some(chave);
            self.timer(T_ARMADO, MS_CONFIRMAR);
            let verbo = if acao == Acao::Matar { "matar" } else { "parar" };
            self.avisar(format!("Clique de novo para {verbo} {}", p.nome));
        }
    }

    fn apertar(&mut self, x: f32, y: f32) {
        self.alvo = self.em(x, y);
        match self.alvo {
            Alvo::Pilula => unsafe {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                self.arrasto = Some((p.x - self.pos.0, p.y - self.pos.1));
                SetCapture(self.hwnd);
            },
            Alvo::Pontos => self.alternar_painel(),
            Alvo::AbaGpu => self.trocar_aba(false),
            Alvo::AbaSistema => self.trocar_aba(true),
            Alvo::Botao(i, a) => self.clicar_acao(i, a),
            Alvo::Rolagem => {
                if let Some((r, curso)) = self.ret_rolagem() {
                    if !r.contem(r.x + 1.0, y) {
                        let topo = self.ret_lista().y;
                        self.rolagem = ((y - topo - r.a / 2.0) / curso).clamp(0.0, 1.0) * self.rolagem_max();
                    }
                    self.arrasto_rolagem = self.ret_rolagem().map(|(r, _)| y - r.y);
                    unsafe { SetCapture(self.hwnd); }
                }
            }
            _ => {}
        }
        self.desenhar();
    }

    fn mover_mouse(&mut self, x: f32, y: f32) {
        if let Some((dx, dy)) = self.arrasto {
            let mut p = POINT::default();
            unsafe { let _ = GetCursorPos(&mut p); }
            let nova = (p.x - dx, p.y - dy);
            if nova != self.pos {
                self.pos = nova;
                self.atualizar_escala();
                self.desenhar();
            }
            return;
        }
        if let Some(d) = self.arrasto_rolagem {
            if let Some((_, curso)) = self.ret_rolagem() {
                let topo = self.ret_lista().y;
                self.rolagem = ((y - d - topo) / curso.max(1.0)).clamp(0.0, 1.0) * self.rolagem_max();
                self.desenhar();
            }
            return;
        }
        let a = self.em(x, y);
        if a != self.alvo {
            self.alvo = a;
            self.desenhar();
        }
        unsafe {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0,
            };
            let _ = TrackMouseEvent(&mut t);
        }
    }

    fn soltar(&mut self) {
        if self.arrasto.take().is_some() {
            self.encaixar();
            if self.aberto {
                self.escolher_lado();
            }
            self.cfg.pos = Some(self.pos);
            self.salvar_depois();
        }
        self.arrasto_rolagem = None;
        self.desenhar();
    }

    // ------------------------------------------------------------ posição

    fn monitor(&self) -> (HMONITOR, RECT, RECT) {
        unsafe {
            let centro = POINT {
                x: self.pos.0 + self.px(LARGURA / 2.0),
                y: self.pos.1 + self.px(ALT_PILULA / 2.0),
            };
            let m = MonitorFromPoint(centro, MONITOR_DEFAULTTONEAREST);
            let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(m, &mut i);
            (m, i.rcMonitor, i.rcWork)
        }
    }

    fn atualizar_escala(&mut self) {
        let (m, ..) = self.monitor();
        let (mut x, mut y) = (96, 96);
        unsafe { let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y); }
        let nova = x as f32 / 96.0;
        if nova != self.escala {
            if let Some((dx, dy)) = &mut self.arrasto {
                // Mantém o mesmo ponto da pílula sob o mouse ao trocar de monitor.
                *dx = (*dx as f32 * nova / self.escala) as i32;
                *dy = (*dy as f32 * nova / self.escala) as i32;
            }
            self.escala = nova;
        }
    }

    /// Traz a pílula inteira para dentro do monitor mais próximo.
    fn encaixar(&mut self) {
        self.atualizar_escala();
        let (_, r, _) = self.monitor();
        let (l, a) = (self.px(LARGURA), self.px(ALT_PILULA));
        self.pos.0 = self.pos.0.min(r.right - l).max(r.left);
        self.pos.1 = self.pos.1.min(r.bottom - a).max(r.top);
    }

    fn canto_padrao(&mut self) {
        self.pos = (0, 0); // monitor principal
        self.atualizar_escala();
        let (_, _, r) = self.monitor();
        self.pos = (r.right - self.px(LARGURA + 24.0), r.top + self.px(16.0));
    }

    fn escolher_lado(&mut self) {
        let (_, r, _) = self.monitor();
        let precisa = self.px(VAO_PAINEL + ALT_PAINEL);
        let abaixo = r.bottom - (self.pos.1 + self.px(ALT_PILULA));
        self.acima = abaixo < precisa && self.pos.1 - r.top > abaixo;
    }

    fn manter_no_topo(&self) {
        if self.visivel {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        }
    }

    fn mostrar(&mut self, v: bool) {
        self.visivel = v;
        unsafe { let _ = ShowWindow(self.hwnd, if v { SW_SHOWNOACTIVATE } else { SW_HIDE }); }
        if v {
            self.encaixar();
            self.desenhar();
            self.manter_no_topo();
        } else if self.aberto {
            self.alternar_painel();
        }
    }

    fn salvar_depois(&self) {
        self.timer(T_SALVAR, 600);
    }

    fn bandeja(&self, op: NOTIFY_ICON_MESSAGE) {
        unsafe {
            let mut d = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: WM_BANDEJA,
                hIcon: icone(),
                ..Default::default()
            };
            for (a, b) in d.szTip.iter_mut().zip(larga(APP)) {
                *a = b;
            }
            let _ = Shell_NotifyIconW(op, &d);
        }
    }
}

fn icone() -> HICON {
    unsafe {
        let i = GetModuleHandleW(None).unwrap_or_default();
        #[allow(clippy::manual_dangling_ptr)]
        LoadIconW(Some(i.into()), PCWSTR(1 as _)).unwrap_or_default()
    }
}

// ---------------------------------------------------------------- Menu

const M_OPACIDADE: [(usize, f32, &str); 4] =
    [(10, 0.60, "Opacidade 60%"), (11, 0.75, "Opacidade 75%"), (12, 0.82, "Opacidade 82%"), (13, 0.92, "Opacidade 92%")];

fn menu(hwnd: HWND) {
    let Some((cfg, visivel)) = com(|a| (a.cfg.clone(), a.visivel)) else { return };
    let inicio = config::inicia_com_windows();
    let escolha = unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let item = |id: usize, texto: &str, marcado: bool| {
            let t = larga(texto);
            let f = if marcado { MF_STRING | MF_CHECKED } else { MF_STRING };
            let _ = AppendMenuW(m, f, id, PCWSTR(t.as_ptr()));
        };
        let linha = || { let _ = AppendMenuW(m, MF_SEPARATOR, 0, None); };
        let titulo = larga(&format!("{APP} {VERSAO}"));
        let _ = AppendMenuW(m, MF_STRING | MF_GRAYED, 0, PCWSTR(titulo.as_ptr()));
        linha();
        for (id, v, t) in M_OPACIDADE {
            item(id, t, (cfg.opacidade - v).abs() < 0.01);
        }
        linha();
        item(20, "Tema escuro", !cfg.claro);
        item(21, "Tema claro", cfg.claro);
        linha();
        item(30, "Iniciar com o Windows", inicio);
        item(31, "Voltar ao canto da tela", false);
        item(32, if visivel { "Ocultar" } else { "Mostrar" }, false);
        linha();
        item(40, "Sair", false);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd); // sem isso o menu não fecha ao clicar fora
        let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None);
        let _ = DestroyMenu(m);
        r.0 as usize
    };
    match escolha {
        30 => {
            let ok = config::definir_inicio(!inicio);
            if !ok {
                com(|a| { a.avisar("Falhou: não foi possível alterar o início automático".into()); a.desenhar() });
            }
        }
        40 => unsafe { let _ = DestroyWindow(hwnd); },
        0 => {}
        _ => {
            com(|a| {
                match escolha {
                    20 | 21 => a.cfg.claro = escolha == 21,
                    31 => {
                        if !a.visivel { a.mostrar(true); }
                        a.canto_padrao();
                        a.escolher_lado();
                        a.cfg.pos = Some(a.pos);
                    }
                    32 => a.mostrar(!a.visivel),
                    n => {
                        if let Some(o) = M_OPACIDADE.iter().find(|o| o.0 == n) { a.cfg.opacidade = o.1; }
                    }
                }
                a.salvar_depois();
                a.desenhar();
            });
        }
    }
}

// ---------------------------------------------------------------- Janela

unsafe extern "system" fn procedimento(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ponto = |a: &App| {
        let (x, y) = (l.0 as i16 as f32, (l.0 >> 16) as i16 as f32);
        (x / a.escala, y / a.escala)
    };
    match msg {
        WM_EVENTO => {
            let evs = std::mem::take(&mut *EVENTOS.lock().unwrap());
            com(|a| evs.into_iter().for_each(|e| a.receber(e)));
        }
        WM_TIMER => {
            com(|a| match w.0 {
                T_ANIMAR => a.passo(),
                T_PROCESSOS => a.pedir_processos(),
                T_SALVAR => { a.parar_timer(T_SALVAR); a.cfg.salvar(); }
                T_ARMADO => { a.desarmar(); a.pedir_processos(); a.desenhar(); }
                T_AVISO => { a.parar_timer(T_AVISO); a.aviso.clear(); a.desenhar(); }
                _ => {}
            });
        }
        WM_LBUTTONDOWN => { com(|a| { let (x, y) = ponto(a); a.apertar(x, y) }); }
        WM_LBUTTONDBLCLK => {
            com(|a| {
                let (x, y) = ponto(a);
                if a.em(x, y) == Alvo::Pilula { a.alternar_painel() } else { a.apertar(x, y) }
            });
        }
        WM_MOUSEMOVE => { com(|a| { let (x, y) = ponto(a); a.mover_mouse(x, y) }); }
        WM_LBUTTONUP => {
            com(|a| a.soltar());
            let _ = ReleaseCapture();
        }
        WM_CAPTURECHANGED => { com(|a| if a.arrasto.is_some() || a.arrasto_rolagem.is_some() { a.soltar() }); }
        WM_MOUSELEAVE => { com(|a| { a.alvo = Alvo::Nada; a.desenhar() }); }
        WM_RBUTTONUP => menu(h),
        WM_MOUSEWHEEL => {
            com(|a| {
                let d = (w.0 >> 16) as i16 as f32 / 120.0;
                a.rolar(-d * ALT_LINHA * 2.0);
                let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(h, &mut p);
                a.alvo = a.em(p.x as f32 / a.escala, p.y as f32 / a.escala);
                a.desenhar();
            });
        }
        WM_KEYDOWN => {
            com(|a| if a.aberto {
                match VIRTUAL_KEY(w.0 as u16) {
                    VK_ESCAPE => return a.alternar_painel(),
                    VK_DOWN => a.rolar(ALT_LINHA),
                    VK_UP => a.rolar(-ALT_LINHA),
                    VK_NEXT => a.rolar(LISTA.a),
                    VK_PRIOR => a.rolar(-LISTA.a),
                    VK_HOME => a.rolar(f32::MIN),
                    VK_END => a.rolar(f32::MAX),
                    _ => return,
                }
                a.desenhar();
            });
        }
        WM_BANDEJA => match l.0 as u32 {
            WM_LBUTTONUP => { com(|a| a.mostrar(!a.visivel)); }
            WM_RBUTTONUP => menu(h),
            _ => {}
        },
        WM_REAPARECER => { com(|a| a.mostrar(true)); }
        // Resolução, escala ou monitores mudaram: volta para uma posição visível.
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            com(|a| if a.arrasto.is_none() { a.encaixar(); a.desenhar() });
        }
        WM_CLOSE => { com(|a| a.mostrar(false)); }
        WM_ENDSESSION => { com(|a| a.cfg.salvar()); }
        WM_DESTROY => {
            com(|a| { a.cfg.salvar(); a.bandeja(NIM_DELETE) });
            PostQuitMessage(0);
        }
        m if m == mensagem_barra() => { com(|a| a.bandeja(NIM_ADD)); } // o Explorer reiniciou
        _ => return DefWindowProcW(h, msg, w, l),
    }
    LRESULT(0)
}

fn mensagem_barra() -> u32 {
    use std::sync::OnceLock;
    static M: OnceLock<u32> = OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

// ---------------------------------------------------------------- Threads

fn thread_leituras(hwnd: isize) {
    let (mut cpu, mut gpu) = (sistema::Cpu::default(), LeitorGpu::novo());
    cpu.ler();
    gpu.ler();
    std::thread::sleep(Duration::from_millis(300));
    loop {
        enviar(hwnd, Evento::Leituras { cpu: cpu.ler(), ram: sistema::ram(), gpu: gpu.ler(), nome: gpu.nome() });
        std::thread::sleep(Duration::from_millis(MS_LEITURA));
    }
}

fn thread_processos(hwnd: isize, pedidos: std::sync::mpsc::Receiver<bool>) {
    let gpu = ProcessosGpu::novo();
    let mut medidor = sistema::MedidorCpu::default();
    let mut ultima: Option<Instant> = None;
    while let Ok(da_aba_sistema) = pedidos.recv() {
        // Uso é a diferença entre duas leituras; se a última é antiga, faz uma agora.
        if ultima.is_none_or(|u| u.elapsed() > Duration::from_secs(6)) {
            gpu.coletar();
            medidor.medir(&sistema::processos());
            std::thread::sleep(Duration::from_millis(350));
        }
        let procs = sistema::processos();
        let cpu = medidor.medir(&procs);
        let na_gpu = gpu.ler();
        let servicos = sistema::servicos();
        ultima = Some(Instant::now());

        let mut itens: Vec<_> = procs
            .iter()
            .filter_map(|p| {
                if da_aba_sistema { Some((p, p.mem, None)) } else { na_gpu.get(&p.pid).map(|u| (p, u.mem, Some(u))) }
            })
            .collect();
        itens.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.pid.cmp(&b.0.pid)));
        itens.truncate(if da_aba_sistema { MAX_SISTEMA } else { MAX_GPU });
        let lista = itens
            .into_iter()
            .map(|(p, mem, uso)| {
                let sv = servicos.get(&p.pid).cloned().unwrap_or_default();
                let mut meta = format!("PID {}", p.pid);
                match sv.as_slice() {
                    [] => {}
                    [s] => meta += &format!(" · {s}"),
                    v => meta += &format!(" · {} serviços", v.len()),
                }
                meta += &match uso {
                    Some(u) => format!(" · GPU {:.1}%", u.uso),
                    None => format!(" · CPU {:.1}%", cpu.get(&p.pid).copied().unwrap_or(0.0)),
                };
                Linha {
                    pid: p.pid,
                    criado: p.criado,
                    nome: sistema::nome_exibicao(p.pid, &p.nome),
                    meta,
                    tag: match uso { Some(u) if u.compute && u.grafico => "C+G", Some(u) if u.compute => "C", Some(u) if u.grafico => "G", _ => "" },
                    mem,
                    protegido: sistema::protegido(p.pid, &p.nome, &sv),
                    servicos: sv,
                }
            })
            .collect();
        enviar(hwnd, Evento::Processos { sistema: da_aba_sistema, lista, gpu_ok: gpu.disponivel() });
    }
}

// ---------------------------------------------------------------- Início

pub fn rodar() {
    unsafe {
        let _unica = CreateMutexW(None, true, w!("Local\\StatsOverlay.InstanciaUnica"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(CLASSE, None) {
                let _ = PostMessageW(Some(h), WM_REAPARECER, WPARAM(0), LPARAM(0));
            }
            return;
        }
        if let Err(e) = iniciar() {
            let m = larga(&format!("Não foi possível abrir o {APP}.\n\n{e}"));
            MessageBoxW(None, PCWSTR(m.as_ptr()), PCWSTR(larga(APP).as_ptr()), MB_OK | MB_ICONERROR);
        }
    }
}

unsafe fn iniciar() -> windows::core::Result<()> {
    config::corrigir_inicio();
    let inst = GetModuleHandleW(None)?;
    let classe = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(procedimento),
        hInstance: inst.into(),
        hIcon: icone(),
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        lpszClassName: CLASSE,
        ..Default::default()
    };
    if RegisterClassExW(&classe) == 0 {
        return Err(windows::core::Error::from_thread());
    }
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, CLASSE, PCWSTR(larga(APP).as_ptr()),
        WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None,
    )?;
    let (tx, rx) = channel();
    let cfg = Config::carregar();
    let mut app = App {
        hwnd,
        tela: Tela::nova()?,
        pos: cfg.pos.unwrap_or_default(),
        cfg,
        escala: 1.0,
        metricas: std::array::from_fn(|_| Metrica { valor: "—".into(), ..Default::default() }),
        nome_gpu: String::new(),
        aberto: false,
        revelado: 0.0,
        acima: false,
        pedidos: tx,
        ocupado: false,
        carregando: false,
        gpu_ok: true,
        lista: vec![],
        rolagem: 0.0,
        alvo: Alvo::Nada,
        armado: None,
        aviso: String::new(),
        arrasto: None,
        arrasto_rolagem: None,
        animando: false,
        visivel: true,
    };
    if app.cfg.pos.is_none() {
        app.canto_padrao();
    }
    app.mostrar(true);
    app.bandeja(NIM_ADD);
    ESTADO.with(|e| *e.borrow_mut() = Some(app));

    let h = hwnd.0 as isize;
    std::thread::spawn(move || thread_leituras(h));
    std::thread::spawn(move || thread_processos(h, rx));

    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).0 > 0 {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::fmt_bytes;
    #[test]
    fn formata() {
        assert_eq!(fmt_bytes(0), "0B");
        assert_eq!(fmt_bytes(512 << 20), "512M");
        assert_eq!(fmt_bytes(46 << 30), "46.0G");
    }
}
