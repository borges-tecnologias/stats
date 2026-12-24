//! Desenho com Direct2D em um bitmap com transparência por pixel.

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Vector2;

pub type Cor = (f32, f32, f32, f32);

#[derive(Clone, Copy)]
pub enum Fonte { Chave, Valor, Sub, Aba, Nome, Meta, Tag }

/// (tamanho, peso) na ordem do enum.
const FONTES: [(f32, i32); 7] = [(9.0, 600), (12.0, 600), (10.0, 400), (11.0, 600), (11.0, 400), (10.0, 400), (9.0, 700)];

#[derive(Clone, Copy, PartialEq)]
pub enum Lado { Esq, Centro, Dir }

#[derive(Clone, Copy, Debug, Default)]
pub struct Ret { pub x: f32, pub y: f32, pub l: f32, pub a: f32 }

impl Ret {
    pub const fn novo(x: f32, y: f32, l: f32, a: f32) -> Self { Ret { x, y, l, a } }
    pub fn contem(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.l && y >= self.y && y < self.y + self.a
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.l, bottom: self.y + self.a }
    }
}

pub struct Tela {
    dw: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    pincel: ID2D1SolidColorBrush,
    formatos: Vec<(IDWriteTextFormat, f32)>, // formato e altura da linha de base
    hdc: HDC,
    dib: HBITMAP,
    tam: (i32, i32),
}

impl Tela {
    pub fn nova() -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let props = |tipo| D2D1_RENDER_TARGET_PROPERTIES {
                r#type: tipo,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                ..Default::default()
            };
            // Por software: o monitor não gasta GPU nem VRAM com ele mesmo.
            let rt = d2d
                .CreateDCRenderTarget(&props(D2D1_RENDER_TARGET_TYPE_SOFTWARE))
                .or_else(|_| d2d.CreateDCRenderTarget(&props(D2D1_RENDER_TARGET_TYPE_DEFAULT)))?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let pincel = rt.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)?;
            let familia = familia(&dw);
            let mut formatos = vec![];
            for (tam, peso) in FONTES {
                let f = dw.CreateTextFormat(
                    familia, None, DWRITE_FONT_WEIGHT(peso), DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL, tam, w!("pt-BR"),
                )?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                let sinal = dw.CreateEllipsisTrimmingSign(&f)?;
                let corte = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                f.SetTrimming(&corte, &sinal)?;
                let l = dw.CreateTextLayout(&[b'0' as u16], &f, 100.0, 100.0)?;
                let (mut m, mut n) = ([DWRITE_LINE_METRICS::default()], 0);
                l.GetLineMetrics(Some(&mut m), &mut n)?;
                formatos.push((f, m[0].baseline));
            }
            let hdc = CreateCompatibleDC(None);
            Ok(Tela { dw, rt, pincel, formatos, hdc, dib: HBITMAP::default(), tam: (0, 0) })
        }
    }

    pub fn iniciar(&mut self, tam: (i32, i32), escala: f32) -> Result<()> {
        unsafe {
            if tam != self.tam {
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: tam.0,
                        biHeight: -tam.1,
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let novo = CreateDIBSection(Some(self.hdc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
                SelectObject(self.hdc, novo.into());
                if !self.dib.is_invalid() {
                    let _ = DeleteObject(self.dib.into());
                }
                self.dib = novo;
                self.tam = tam;
            }
            self.rt.BindDC(self.hdc, &RECT { left: 0, top: 0, right: tam.0, bottom: tam.1 })?;
            self.rt.SetDpi(96.0 * escala, 96.0 * escala);
            self.rt.BeginDraw();
            self.rt.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            Ok(())
        }
    }

    /// Conclui o quadro e o coloca na janela, na posição dada.
    pub fn publicar(&mut self, hwnd: HWND, pos: (i32, i32)) -> Result<()> {
        unsafe {
            self.rt.EndDraw(None, None)?;
            let _ = GdiFlush();
            let mistura = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                hwnd, None, Some(&POINT { x: pos.0, y: pos.1 }),
                Some(&SIZE { cx: self.tam.0, cy: self.tam.1 }), Some(self.hdc),
                Some(&POINT::default()), COLORREF(0), Some(&mistura), ULW_ALPHA,
            )
        }
    }

    fn cor(&self, c: Cor) -> &ID2D1SolidColorBrush {
        unsafe { self.pincel.SetColor(&D2D1_COLOR_F { r: c.0, g: c.1, b: c.2, a: c.3 }) };
        &self.pincel
    }

    pub fn caixa(&self, r: Ret, raio: f32, c: Cor) {
        let rr = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: raio, radiusY: raio };
        unsafe { self.rt.FillRoundedRectangle(&rr, self.cor(c)) }
    }

    pub fn borda(&self, r: Ret, raio: f32, c: Cor) {
        let i = Ret::novo(r.x + 0.5, r.y + 0.5, r.l - 1.0, r.a - 1.0);
        let rr = D2D1_ROUNDED_RECT { rect: i.d2d(), radiusX: raio - 0.5, radiusY: raio - 0.5 };
        unsafe { self.rt.DrawRoundedRectangle(&rr, self.cor(c), 1.0, None) }
    }

    pub fn elipse(&self, x: f32, y: f32, rx: f32, ry: f32, c: Cor) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: rx, radiusY: ry };
        unsafe { self.rt.FillEllipse(&e, self.cor(c)) }
    }

    pub fn recortar(&self, r: Ret) {
        unsafe { self.rt.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) }
    }

    pub fn fim_recorte(&self) {
        unsafe { self.rt.PopAxisAlignedClip() }
    }

    fn layout(&self, t: &str, f: Fonte, larg: f32) -> Option<IDWriteTextLayout> {
        let u: Vec<u16> = t.encode_utf16().collect();
        unsafe { self.dw.CreateTextLayout(&u, &self.formatos[f as usize].0, larg.max(0.0), 40.0).ok() }
    }

    /// Escreve com a linha de base em `base` e devolve a largura ocupada.
    pub fn texto(&self, t: &str, f: Fonte, x: f32, base: f32, larg: f32, lado: Lado, c: Cor) -> f32 {
        let Some(l) = self.layout(t, f, larg) else { return 0.0 };
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            let dx = match lado {
                Lado::Esq => 0.0,
                Lado::Centro => (larg - m.width) / 2.0,
                Lado::Dir => larg - m.width,
            };
            let o = Vector2 { X: x + dx, Y: base - self.formatos[f as usize].1 };
            self.rt.DrawTextLayout(o, &l, self.cor(c), D2D1_DRAW_TEXT_OPTIONS_NONE);
            m.widthIncludingTrailingWhitespace
        }
    }

    /// Caveira de 13 px centrada em (x, y); `furo` é a cor dos olhos.
    pub fn caveira(&self, x: f32, y: f32, c: Cor, furo: Cor) {
        // Desenhada opaca e recortada pela cor de fundo, para as partes não somarem transparência.
        self.elipse(x, y - 1.2, 5.6, 5.0, c);
        self.caixa(Ret::novo(x - 3.2, y + 1.8, 6.4, 4.2), 1.2, c);
        self.elipse(x - 2.2, y - 0.9, 1.5, 1.6, furo);
        self.elipse(x + 2.2, y - 0.9, 1.5, 1.6, furo);
        self.caixa(Ret::novo(x - 0.45, y + 1.5, 0.9, 1.4), 0.4, furo);
        self.caixa(Ret::novo(x - 1.5, y + 3.9, 0.7, 2.2), 0.0, furo);
        self.caixa(Ret::novo(x + 0.8, y + 3.9, 0.7, 2.2), 0.0, furo);
    }

    pub fn quadrado(&self, x: f32, y: f32, c: Cor) {
        self.caixa(Ret::novo(x - 4.0, y - 4.0, 8.0, 8.0), 1.6, c);
    }

}

/// A fonte do Windows 11, com a clássica como reserva.
fn familia(dw: &IDWriteFactory) -> PCWSTR {
    unsafe {
        let mut c = None;
        if dw.GetSystemFontCollection(&mut c, false).is_ok() {
            if let Some(c) = c {
                let (mut i, mut existe) = (0, windows::core::BOOL(0));
                let nome = w!("Segoe UI Variable Text");
                if c.FindFamilyName(nome, &mut i, &mut existe).is_ok() && existe.as_bool() {
                    return nome;
                }
            }
        }
        w!("Segoe UI")
    }
}
