#!/usr/bin/env python3
"""
Stats Overlay — monitor flutuante de GPU e RAM para Ubuntu (GNOME).

Uma pílula translúcida, sempre acima das outras janelas, mostra o uso da GPU,
da VRAM e da RAM. O botão de 3 pontos abre o painel de processos (GPU e
sistema), com ações de parar (■) e matar (☠) cada processo.
"""

import os

# No GNOME/Wayland um cliente nativo não pode ficar "sempre no topo" nem escolher
# a própria posição. Rodando via XWayland, o Mutter respeita essas dicas.
os.environ.setdefault("GDK_BACKEND", "x11")

import json
import shutil
import signal
import subprocess
import threading
import xml.etree.ElementTree as ET
from pathlib import Path

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("Pango", "1.0")
from gi.repository import Gdk, GLib, Gtk, Pango  # noqa: E402

import psutil  # noqa: E402

APP_NAME = "Stats Overlay"
VERSION = "1.1.0"
CONFIG_DIR = Path(GLib.get_user_config_dir()) / "stats-overlay"
CONFIG_FILE = CONFIG_DIR / "config.json"

STATS_INTERVAL_MS = 1500
PROC_INTERVAL_MS = 2500
CONFIRM_TIMEOUT_MS = 3000
MAX_SYSTEM_PROCS = 25

# Processos cuja morte derruba a sessão gráfica: ações desabilitadas.
PROTECTED_NAMES = {
    "gnome-shell", "Xwayland", "Xorg", "gdm", "gdm-wayland-session",
    "gnome-session-binary", "systemd", "dbus-daemon", "dbus-broker",
    "pipewire", "wireplumber", "polkitd", "systemd-logind",
}

DEFAULT_CONFIG = {"x": None, "y": None, "opacity": 0.82, "tab": "gpu"}

# --------------------------------------------------------------------------- #
# Estilo
# --------------------------------------------------------------------------- #
CSS = b"""
* {
    font-family: "Inter", "Ubuntu", "Cantarell", sans-serif;
}
window, .root {
    background-color: transparent;
}
.pill {
    background-color: rgba(18, 20, 26, ALPHA);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 14px;
    padding: 6px 6px 6px 14px;
}
.panel {
    background-color: rgba(18, 20, 26, ALPHA_PANEL);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 14px;
    padding: 10px;
    margin-top: 6px;
}
.label-key {
    color: rgba(255, 255, 255, 0.45);
    font-size: 9px;
    font-weight: 600;
    letter-spacing: 1px;
}
.label-val {
    color: rgba(255, 255, 255, 0.92);
    font-size: 12px;
    font-weight: 600;
    font-feature-settings: "tnum";
}
.label-sub {
    color: rgba(255, 255, 255, 0.40);
    font-size: 10px;
    font-feature-settings: "tnum";
}
.sep {
    background-color: rgba(255, 255, 255, 0.07);
    min-width: 1px;
    margin: 4px 2px;
}
button.dots, button.tab, button.act {
    background: transparent;
    background-image: none;
    border: none;
    box-shadow: none;
    text-shadow: none;
    outline: none;
    -gtk-icon-shadow: none;
}
button.dots {
    color: rgba(255, 255, 255, 0.40);
    font-size: 13px;
    font-weight: 800;
    padding: 0 8px;
    min-height: 26px;
    border-radius: 9px;
}
button.dots:hover { color: rgba(255, 255, 255, 0.9); background-color: rgba(255,255,255,0.07); }
button.dots.open  { color: #8ab4ff; background-color: rgba(138,180,255,0.12); }

button.tab {
    color: rgba(255, 255, 255, 0.45);
    font-size: 11px;
    font-weight: 600;
    padding: 3px 12px;
    border-radius: 8px;
    min-height: 0;
}
button.tab:hover   { color: rgba(255, 255, 255, 0.85); }
button.tab.active  { color: #ffffff; background-color: rgba(255,255,255,0.09); }

.row { padding: 3px 4px; border-radius: 8px; }
.row:hover { background-color: rgba(255, 255, 255, 0.04); }
.p-name { color: rgba(255,255,255,0.88); font-size: 11px; }
.p-meta { color: rgba(255,255,255,0.38); font-size: 10px; font-feature-settings: "tnum"; }
.p-mem  { color: rgba(255,255,255,0.70); font-size: 11px; font-feature-settings: "tnum"; }
.p-tag  { color: #8ab4ff; font-size: 9px; font-weight: 700; }

button.act {
    color: rgba(255, 255, 255, 0.30);
    font-size: 13px;
    padding: 0 6px;
    min-height: 22px;
    min-width: 0;
    border-radius: 7px;
}
button.act.stop:hover  { color: #ffc46b; background-color: rgba(255,196,107,0.10); }
button.act.kill:hover  { color: #ff6b6b; background-color: rgba(255,107,107,0.10); }
button.act:disabled, button.act:disabled label { color: rgba(255,255,255,0.10); }
button.act.armed       { color: #ffffff; background-color: rgba(255,80,80,0.75); }
button.act.armed-stop  { color: #1a1a1a; background-color: rgba(255,196,107,0.90); }

.hint  { color: rgba(255,255,255,0.32); font-size: 10px; }
.toast { color: #ffc46b; font-size: 10px; }
.empty { color: rgba(255,255,255,0.35); font-size: 11px; padding: 16px; }

scrolledwindow, viewport { background: transparent; border: none; box-shadow: none; }
scrolledwindow undershoot, scrolledwindow overshoot { background: none; box-shadow: none; }
.list { padding-top: 4px; }
scrollbar, scrollbar slider { min-width: 4px; background: transparent; border: none; }
scrollbar slider { background-color: rgba(255,255,255,0.15); border-radius: 4px; }
"""


def load_config():
    try:
        data = json.loads(CONFIG_FILE.read_text())
        return {**DEFAULT_CONFIG, **data}
    except (OSError, ValueError):
        return dict(DEFAULT_CONFIG)


def save_config(cfg):
    try:
        CONFIG_DIR.mkdir(parents=True, exist_ok=True)
        CONFIG_FILE.write_text(json.dumps(cfg, indent=2))
    except OSError:
        pass


def fmt_bytes(n):
    n = float(n)
    for unit in ("B", "K", "M", "G", "T"):
        if n < 1024 or unit == "T":
            return f"{n:.0f}{unit}" if unit in ("B", "K", "M") else f"{n:.1f}{unit}"
        n /= 1024
    return f"{n:.1f}T"


def level_color(frac):
    """Azul suave → âmbar → vermelho, conforme a carga."""
    if frac < 0.6:
        return (0.54, 0.71, 1.0)
    if frac < 0.85:
        return (1.0, 0.77, 0.42)
    return (1.0, 0.42, 0.42)


# --------------------------------------------------------------------------- #
# Coleta de dados
# --------------------------------------------------------------------------- #
class GpuReader:
    """Lê dados da GPU via nvidia-smi; tem fallback simples para AMD (sysfs)."""

    def __init__(self):
        self.nvidia = shutil.which("nvidia-smi")
        self.amd_dev = None
        if not self.nvidia:
            for card in sorted(Path("/sys/class/drm").glob("card[0-9]")):
                if (card / "device" / "gpu_busy_percent").exists():
                    self.amd_dev = card / "device"
                    break

    @property
    def available(self):
        return bool(self.nvidia or self.amd_dev)

    def stats(self):
        """Retorna dict com util (%), mem_used/mem_total (bytes), temp, name."""
        if self.nvidia:
            try:
                out = subprocess.run(
                    [self.nvidia, "--query-gpu=name,utilization.gpu,memory.used,"
                     "memory.total,temperature.gpu", "--format=csv,noheader,nounits"],
                    capture_output=True, text=True, timeout=3,
                ).stdout.strip().splitlines()[0]
                name, util, used, total, temp = [s.strip() for s in out.split(",")]
                return {
                    "name": name,
                    "util": float(util),
                    "mem_used": float(used) * 1024 ** 2,
                    "mem_total": float(total) * 1024 ** 2,
                    "temp": temp,
                }
            except (subprocess.SubprocessError, OSError, IndexError, ValueError):
                return None
        if self.amd_dev:
            try:
                rd = lambda f: (self.amd_dev / f).read_text().strip()  # noqa: E731
                return {
                    "name": "AMD GPU",
                    "util": float(rd("gpu_busy_percent")),
                    "mem_used": float(rd("mem_info_vram_used")),
                    "mem_total": float(rd("mem_info_vram_total")),
                    "temp": "",
                }
            except (OSError, ValueError):
                return None
        return None

    def processes(self):
        """Processos usando a GPU: lista de dicts (pid, name, type, mem)."""
        if not self.nvidia:
            return []
        try:
            xml = subprocess.run(
                [self.nvidia, "-q", "-x"], capture_output=True, text=True, timeout=5
            ).stdout
            root = ET.fromstring(xml)
        except (subprocess.SubprocessError, OSError, ET.ParseError):
            return []
        procs = []
        for p in root.iter("process_info"):
            try:
                pid = int(p.findtext("pid"))
            except (TypeError, ValueError):
                continue
            mem_txt = (p.findtext("used_memory") or "0 MiB").split()[0]
            try:
                mem = float(mem_txt) * 1024 ** 2
            except ValueError:
                mem = 0.0
            procs.append({
                "pid": pid,
                "name": proc_display_name(pid, p.findtext("process_name") or "?"),
                "type": p.findtext("type") or "",
                "mem": mem,
            })
        procs.sort(key=lambda d: d["mem"], reverse=True)
        return procs


def proc_display_name(pid, fallback):
    try:
        proc = psutil.Process(pid)
        name = proc.name()
        cmd = proc.cmdline()
        # Para interpretadores, mostrar o script ajuda a identificar o processo.
        if name.startswith(("python", "node", "java", "ruby", "perl")) and len(cmd) > 1:
            script = next((c for c in cmd[1:] if not c.startswith("-")), None)
            if script:
                return f"{name} · {os.path.basename(script)}"
        return name
    except (psutil.Error, OSError):
        return os.path.basename(fallback.split()[0]) if fallback else "?"


class SysProcReader:
    """Top processos do sistema por memória, com CPU%."""

    def __init__(self):
        self._cache = {}

    def processes(self):
        seen = {}
        rows = []
        for proc in psutil.process_iter(["pid", "name", "memory_info", "username"]):
            pid = proc.info["pid"]
            cached = self._cache.get(pid)
            if cached is None:
                cached = proc
                try:
                    cached.cpu_percent(None)  # primeira leitura "arma" o contador
                except psutil.Error:
                    continue
            seen[pid] = cached
            mi = proc.info.get("memory_info")
            if not mi:
                continue
            rows.append((cached, proc.info["name"] or "?", mi.rss))
        self._cache = seen
        rows.sort(key=lambda r: r[2], reverse=True)
        ncpu = psutil.cpu_count() or 1
        result = []
        for proc, name, rss in rows[:MAX_SYSTEM_PROCS]:
            try:
                cpu = proc.cpu_percent(None) / ncpu
            except psutil.Error:
                cpu = 0.0
            result.append({"pid": proc.pid, "name": proc_display_name(proc.pid, name),
                           "mem": rss, "cpu": cpu})
        return result


# --------------------------------------------------------------------------- #
# Ações sobre processos
# --------------------------------------------------------------------------- #
def systemd_unit_of(pid):
    """Retorna (unidade, escopo) se o processo pertence a um .service, senão None.

    escopo é "system" ou "user".
    """
    try:
        cgroup = Path(f"/proc/{pid}/cgroup").read_text()
    except OSError:
        return None
    for line in cgroup.splitlines():
        path = line.split(":", 2)[-1]
        parts = [p for p in path.split("/") if p]
        services = [p for p in parts if p.endswith(".service")]
        if not services:
            continue
        unit = services[-1]
        # user@1000.service é o gerenciador do usuário, não um serviço a parar.
        if unit.startswith("user@"):
            return None
        scope = "user" if any(p.startswith("user@") for p in parts) else "system"
        return unit, scope
    return None


def is_protected(pid):
    if pid in (1, os.getpid()):
        return True
    try:
        return psutil.Process(pid).name() in PROTECTED_NAMES
    except psutil.Error:
        return False


def is_own_process(pid):
    try:
        return psutil.Process(pid).uids().real == os.getuid()
    except psutil.Error:
        return False


def run_privileged(argv):
    """Executa via pkexec (o GNOME pede a senha em um diálogo)."""
    pkexec = shutil.which("pkexec")
    if not pkexec:
        return False, "pkexec não encontrado"
    r = subprocess.run([pkexec, *argv], capture_output=True, text=True)
    if r.returncode == 0:
        return True, ""
    return False, (r.stderr.strip() or f"código {r.returncode}")


def send_signal(pid, sig):
    if is_protected(pid):
        return False, "processo protegido (derrubaria a sessão)"
    if is_own_process(pid):
        try:
            os.kill(pid, sig)
            return True, ""
        except ProcessLookupError:
            return True, ""
        except PermissionError as e:
            return False, str(e)
    return run_privileged(["kill", f"-{int(sig)}", str(pid)])


def kill_process(pid):
    """☠ — encerramento imediato (SIGKILL)."""
    ok, err = send_signal(pid, signal.SIGKILL)
    return ok, (f"PID {pid} morto" if ok else f"Falhou: {err}")


def stop_process(pid):
    """■ — para o serviço systemd do processo, ou envia SIGTERM (encerramento limpo)."""
    if is_protected(pid):
        return False, "Falhou: processo protegido (derrubaria a sessão)"
    unit = systemd_unit_of(pid)
    if unit:
        name, scope = unit
        if scope == "user":
            r = subprocess.run(["systemctl", "--user", "stop", name],
                               capture_output=True, text=True)
            ok, err = r.returncode == 0, r.stderr.strip()
        else:
            ok, err = run_privileged(["systemctl", "stop", name])
        return ok, (f"Serviço {name} parado" if ok else f"Falhou: {err}")
    ok, err = send_signal(pid, signal.SIGTERM)
    return ok, (f"PID {pid} encerrado (SIGTERM)" if ok else f"Falhou: {err}")


# --------------------------------------------------------------------------- #
# Widgets
# --------------------------------------------------------------------------- #
class MiniBar(Gtk.DrawingArea):
    """Barra fina e arredondada com transição suave."""

    def __init__(self, width=44, height=4):
        super().__init__()
        self.set_size_request(width, height)
        self.set_valign(Gtk.Align.CENTER)
        self.value = 0.0
        self.target = 0.0
        self._anim = None
        self.connect("draw", self._on_draw)

    def set_fraction(self, frac):
        self.target = max(0.0, min(1.0, frac))
        if self._anim is None:
            self._anim = GLib.timeout_add(16, self._step)

    def _step(self):
        diff = self.target - self.value
        if abs(diff) < 0.002:
            self.value = self.target
            self._anim = None
            self.queue_draw()
            return False
        self.value += diff * 0.18
        self.queue_draw()
        return True

    def _on_draw(self, _w, cr):
        w = self.get_allocated_width()
        h = self.get_allocated_height()
        r = h / 2

        def rounded(x, width):
            if width < h:
                width = h
            cr.new_sub_path()
            cr.arc(x + width - r, r, r, -1.5708, 1.5708)
            cr.arc(x + r, r, r, 1.5708, 4.7124)
            cr.close_path()

        cr.set_source_rgba(1, 1, 1, 0.08)
        rounded(0, w)
        cr.fill()
        if self.value > 0.005:
            red, green, blue = level_color(self.value)
            cr.set_source_rgba(red, green, blue, 0.95)
            rounded(0, w * self.value)
            cr.fill()
        return False


class Metric(Gtk.Box):
    def __init__(self, key):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=3)
        top = Gtk.Box(spacing=6)
        k = Gtk.Label(label=key)
        k.get_style_context().add_class("label-key")
        self.val = Gtk.Label(label="—")
        self.val.get_style_context().add_class("label-val")
        self.sub = Gtk.Label(label="")
        self.sub.get_style_context().add_class("label-sub")
        top.pack_start(k, False, False, 0)
        top.pack_start(self.val, False, False, 0)
        top.pack_start(self.sub, False, False, 0)
        self.bar = MiniBar(width=86)
        self.pack_start(top, False, False, 0)
        self.pack_start(self.bar, False, False, 0)

    def update(self, value, sub, frac):
        self.val.set_text(value)
        self.sub.set_text(sub)
        self.bar.set_fraction(frac)


class ActionButton(Gtk.Button):
    """Botão de ação com confirmação em dois cliques (o 1º arma, o 2º executa)."""

    def __init__(self, glyph, kind, tooltip, on_confirm):
        super().__init__(label=glyph)
        self.kind = kind
        self.on_confirm = on_confirm
        self.armed_id = None
        self.set_relief(Gtk.ReliefStyle.NONE)
        self.set_tooltip_text(tooltip)
        ctx = self.get_style_context()
        ctx.add_class("act")
        ctx.add_class(kind)
        self.connect("clicked", self._clicked)
        self.connect("destroy", lambda *_: self._disarm())

    def _armed_class(self):
        return "armed" if self.kind == "kill" else "armed-stop"

    def _clicked(self, _b):
        if self.armed_id is None:
            self.armed_id = GLib.timeout_add(CONFIRM_TIMEOUT_MS, self._timeout)
            self.get_style_context().add_class(self._armed_class())
            if self.on_arm:
                self.on_arm(self.kind)
        else:
            self._disarm()
            self.on_confirm()

    on_arm = None

    def _timeout(self):
        self.armed_id = None
        self.get_style_context().remove_class(self._armed_class())
        return False

    def _disarm(self):
        if self.armed_id is not None:
            GLib.source_remove(self.armed_id)
            self.armed_id = None
        self.get_style_context().remove_class(self._armed_class())

    @property
    def armed(self):
        return self.armed_id is not None


# --------------------------------------------------------------------------- #
# Janela principal
# --------------------------------------------------------------------------- #
class Overlay(Gtk.Window):
    def __init__(self, app):
        super().__init__(application=app, title=APP_NAME)
        self.cfg = load_config()
        self.gpu = GpuReader()
        self.sysprocs = SysProcReader()
        self.panel_open = False
        self.tab = self.cfg.get("tab", "gpu")
        self._busy_stats = False
        self._busy_procs = False
        self._save_id = None
        self._toast_id = None

        self._setup_window()
        self._apply_css()
        self._build()

        self.show_all()
        self.revealer.set_reveal_child(False)
        self.panel_box.hide()
        self._restore_position()

        self._tick_stats()
        GLib.timeout_add(STATS_INTERVAL_MS, self._tick_stats)
        GLib.timeout_add(PROC_INTERVAL_MS, self._tick_procs)

    # -- janela ------------------------------------------------------------ #
    def _setup_window(self):
        self.set_decorated(False)
        self.set_resizable(False)
        self.set_keep_above(True)
        self.set_skip_taskbar_hint(True)
        self.set_skip_pager_hint(True)
        self.set_type_hint(Gdk.WindowTypeHint.UTILITY)
        self.set_accept_focus(True)
        self.stick()  # visível em todas as áreas de trabalho
        self.set_app_paintable(True)
        screen = self.get_screen()
        visual = screen.get_rgba_visual()
        if visual is not None and screen.is_composited():
            self.set_visual(visual)
        self.connect("draw", self._clear_bg)
        self.connect("configure-event", self._on_configure)
        self.connect("key-press-event", self._on_key)

    def _clear_bg(self, _w, cr):
        import cairo
        cr.set_source_rgba(0, 0, 0, 0)
        cr.set_operator(cairo.OPERATOR_SOURCE)
        cr.paint()
        cr.set_operator(cairo.OPERATOR_OVER)
        return False

    def _apply_css(self):
        if not hasattr(self, "_css_provider"):
            self._css_provider = Gtk.CssProvider()
            Gtk.StyleContext.add_provider_for_screen(
                Gdk.Screen.get_default(), self._css_provider,
                Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            )
        a = max(0.30, min(1.0, float(self.cfg.get("opacity", 0.82))))
        css = CSS.replace(b"ALPHA_PANEL", f"{min(1.0, a + 0.08):.2f}".encode())
        css = css.replace(b"ALPHA", f"{a:.2f}".encode())
        self._css_provider.load_from_data(css)

    # -- layout ------------------------------------------------------------ #
    def _build(self):
        root = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        root.get_style_context().add_class("root")
        self.add(root)

        # Pílula (arrastável)
        drag = Gtk.EventBox()
        drag.set_visible_window(False)
        drag.connect("button-press-event", self._on_pill_press)
        pill = Gtk.Box(spacing=12)
        pill.get_style_context().add_class("pill")
        drag.add(pill)
        root.pack_start(drag, False, False, 0)

        self.m_cpu = Metric("CPU")
        self.m_ram = Metric("RAM")
        self.m_gpu = Metric("GPU")
        self.m_vram = Metric("VRAM")
        for i, m in enumerate((self.m_cpu, self.m_ram, self.m_gpu, self.m_vram)):
            if i:
                pill.pack_start(self._sep(), False, False, 0)
            pill.pack_start(m, False, False, 0)

        self.dots = Gtk.Button(label="•••")
        self.dots.set_relief(Gtk.ReliefStyle.NONE)
        self.dots.get_style_context().add_class("dots")
        self.dots.set_valign(Gtk.Align.CENTER)
        self.dots.set_tooltip_text("Processos")
        self.dots.connect("clicked", lambda *_: self.toggle_panel())
        pill.pack_end(self.dots, False, False, 0)

        if not self.gpu.available:
            self.m_gpu.update("n/d", "", 0)
            self.m_vram.update("n/d", "", 0)

        # Painel de processos
        self.revealer = Gtk.Revealer()
        self.revealer.set_transition_type(Gtk.RevealerTransitionType.SLIDE_DOWN)
        self.revealer.set_transition_duration(160)
        root.pack_start(self.revealer, False, False, 0)

        self.panel_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        self.panel_box.get_style_context().add_class("panel")
        self.revealer.add(self.panel_box)

        head = Gtk.Box(spacing=4)
        self.tab_gpu = self._tab_button("GPU", "gpu")
        self.tab_sys = self._tab_button("Processos", "sys")
        head.pack_start(self.tab_gpu, False, False, 0)
        head.pack_start(self.tab_sys, False, False, 0)
        self.toast = Gtk.Label(label="")
        self.toast.get_style_context().add_class("toast")
        self.toast.set_ellipsize(Pango.EllipsizeMode.END)
        self.toast.set_max_width_chars(34)
        head.pack_end(self.toast, False, False, 4)
        self.panel_box.pack_start(head, False, False, 0)

        self.scroller = Gtk.ScrolledWindow()
        self.scroller.set_policy(Gtk.PolicyType.NEVER, Gtk.PolicyType.AUTOMATIC)
        self.scroller.set_min_content_height(260)
        self.scroller.set_max_content_height(260)
        self.list_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
        self.list_box.get_style_context().add_class("list")
        self.scroller.add(self.list_box)
        self.panel_box.pack_start(self.scroller, True, True, 0)

        hint = Gtk.Label(label="■ parar serviço/processo   ☠ matar   — clique 2× para confirmar")
        hint.get_style_context().add_class("hint")
        hint.set_halign(Gtk.Align.START)
        self.panel_box.pack_start(hint, False, False, 0)

        self._refresh_tabs()

    def _sep(self):
        s = Gtk.Box()
        s.get_style_context().add_class("sep")
        return s

    def _tab_button(self, label, key):
        b = Gtk.Button(label=label)
        b.set_relief(Gtk.ReliefStyle.NONE)
        b.get_style_context().add_class("tab")
        b.connect("clicked", lambda *_: self._set_tab(key))
        return b

    def _set_tab(self, key):
        if self.tab == key:
            return
        self.tab = key
        self.cfg["tab"] = key
        self._schedule_save()
        self._refresh_tabs()
        self._reset_scroll = True
        self._tick_procs(force=True)

    def _refresh_tabs(self):
        for b, key in ((self.tab_gpu, "gpu"), (self.tab_sys, "sys")):
            ctx = b.get_style_context()
            (ctx.add_class if self.tab == key else ctx.remove_class)("active")

    # -- interação --------------------------------------------------------- #
    def _on_pill_press(self, _w, event):
        if event.button == 1 and event.type == Gdk.EventType.BUTTON_PRESS:
            self.begin_move_drag(event.button, int(event.x_root), int(event.y_root), event.time)
            return True
        if event.button == 1 and event.type == Gdk.EventType._2BUTTON_PRESS:
            self.toggle_panel()
            return True
        if event.button == 3:
            self._context_menu(event)
            return True
        return False

    def _context_menu(self, event):
        menu = Gtk.Menu()
        title = Gtk.MenuItem(label=f"{APP_NAME} {VERSION}")
        title.set_sensitive(False)
        menu.append(title)
        menu.append(Gtk.SeparatorMenuItem())
        for label, val in (("Opacidade 60%", 0.60), ("Opacidade 75%", 0.75),
                           ("Opacidade 82%", 0.82), ("Opacidade 92%", 0.92)):
            item = Gtk.MenuItem(label=("● " if abs(self.cfg["opacity"] - val) < 0.01 else "   ") + label)
            item.connect("activate", lambda _i, v=val: self._set_opacity(v))
            menu.append(item)
        menu.append(Gtk.SeparatorMenuItem())
        quit_item = Gtk.MenuItem(label="Sair")
        quit_item.connect("activate", lambda *_: self.get_application().quit())
        menu.append(quit_item)
        menu.show_all()
        menu.popup_at_pointer(event)

    def _set_opacity(self, val):
        self.cfg["opacity"] = val
        self._apply_css()
        self._schedule_save()

    def _on_key(self, _w, event):
        if event.keyval == Gdk.KEY_Escape and self.panel_open:
            self.toggle_panel()
            return True
        return False

    def toggle_panel(self):
        self.panel_open = not self.panel_open
        ctx = self.dots.get_style_context()
        if self.panel_open:
            ctx.add_class("open")
            self.panel_box.show_all()
            self._reset_scroll = True
            self.revealer.set_reveal_child(True)
            self._tick_procs(force=True)
        else:
            ctx.remove_class("open")
            self.revealer.set_reveal_child(False)
            GLib.timeout_add(180, self._shrink)

    def _shrink(self):
        if not self.panel_open:
            self.panel_box.hide()
            self.resize(1, 1)
        return False

    # -- posição ----------------------------------------------------------- #
    def _restore_position(self):
        x, y = self.cfg.get("x"), self.cfg.get("y")
        if x is None or y is None:
            display = Gdk.Display.get_default()
            mon = display.get_primary_monitor() or display.get_monitor(0)
            geo = mon.get_workarea()
            w, _h = self.get_size()
            x = geo.x + geo.width - w - 24
            y = geo.y + 16
        self.move(int(x), int(y))

    def _on_configure(self, _w, _event):
        x, y = self.get_position()
        if (x, y) != (self.cfg.get("x"), self.cfg.get("y")):
            self.cfg["x"], self.cfg["y"] = x, y
            self._schedule_save()
        return False

    def _schedule_save(self):
        if self._save_id:
            GLib.source_remove(self._save_id)
        self._save_id = GLib.timeout_add(600, self._do_save)

    def _do_save(self):
        self._save_id = None
        save_config(self.cfg)
        return False

    # -- atualização ------------------------------------------------------- #
    def _tick_stats(self):
        if self._busy_stats:
            return True
        self._busy_stats = True

        def work():
            g = self.gpu.stats() if self.gpu.available else None
            vm = psutil.virtual_memory()
            cpu = psutil.cpu_percent(None)  # % desde a leitura anterior (a 1ª dá 0)
            GLib.idle_add(self._apply_stats, g, vm, cpu)

        threading.Thread(target=work, daemon=True).start()
        return True

    def _apply_stats(self, g, vm, cpu):
        self._busy_stats = False
        self.m_cpu.update(f"{cpu:.0f}%", "", cpu / 100)
        if g:
            temp = f"{g['temp']}°" if g.get("temp") else ""
            self.m_gpu.update(f"{g['util']:.0f}%", temp, g["util"] / 100)
            frac = g["mem_used"] / g["mem_total"] if g["mem_total"] else 0
            self.m_vram.update(fmt_bytes(g["mem_used"]), f"/ {fmt_bytes(g['mem_total'])}", frac)
            self.dots.set_tooltip_text(f"{g['name']} — processos")
        used = vm.total - vm.available
        self.m_ram.update(fmt_bytes(used), f"/ {fmt_bytes(vm.total)}", used / vm.total)
        return False

    def _any_armed(self):
        for row in self.list_box.get_children():
            for b in getattr(row, "action_buttons", ()):
                if b.armed:
                    return True
        return False

    def _tick_procs(self, force=False):
        if not self.panel_open or self._busy_procs:
            return True
        # Não redesenhar a lista enquanto o usuário confirma uma ação.
        if not force and self._any_armed():
            return True
        self._busy_procs = True
        tab = self.tab

        def work():
            data = self.gpu.processes() if tab == "gpu" else self.sysprocs.processes()
            GLib.idle_add(self._apply_procs, tab, data)

        threading.Thread(target=work, daemon=True).start()
        return True

    def _apply_procs(self, tab, data):
        self._busy_procs = False
        if tab != self.tab or not self.panel_open:
            return False
        if self._any_armed():
            return False
        adj = self.scroller.get_vadjustment()
        scroll = 0.0 if getattr(self, "_reset_scroll", False) else adj.get_value()
        self._reset_scroll = False
        for child in self.list_box.get_children():
            child.destroy()
        if not data:
            msg = ("Nenhum processo usando a GPU" if tab == "gpu" and self.gpu.available
                   else "GPU não detectada" if tab == "gpu" else "Sem dados")
            empty = Gtk.Label(label=msg)
            empty.get_style_context().add_class("empty")
            self.list_box.pack_start(empty, False, False, 0)
        for item in data:
            self.list_box.pack_start(self._proc_row(item, tab), False, False, 0)
        self.list_box.show_all()
        GLib.idle_add(lambda: adj.set_value(scroll) or False)
        return False

    def _proc_row(self, item, tab):
        row = Gtk.Box(spacing=8)
        row.get_style_context().add_class("row")
        row.set_size_request(440, -1)

        info = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0)
        name = Gtk.Label(label=item["name"])
        name.get_style_context().add_class("p-name")
        name.set_halign(Gtk.Align.START)
        name.set_ellipsize(Pango.EllipsizeMode.END)
        name.set_max_width_chars(30)
        name.set_tooltip_text(item["name"])
        meta_txt = f"PID {item['pid']}"
        unit = systemd_unit_of(item["pid"])
        if unit:
            meta_txt += f" · {unit[0]}"
        if tab == "sys":
            meta_txt += f" · CPU {item['cpu']:.1f}%"
        meta = Gtk.Label(label=meta_txt)
        meta.get_style_context().add_class("p-meta")
        meta.set_halign(Gtk.Align.START)
        meta.set_ellipsize(Pango.EllipsizeMode.END)
        meta.set_max_width_chars(40)
        info.pack_start(name, False, False, 0)
        info.pack_start(meta, False, False, 0)
        row.pack_start(info, True, True, 0)

        if tab == "gpu" and item.get("type"):
            tag = Gtk.Label(label=item["type"])
            tag.get_style_context().add_class("p-tag")
            tag.set_tooltip_text("C = compute · G = gráfico")
            row.pack_start(tag, False, False, 0)

        mem = Gtk.Label(label=fmt_bytes(item["mem"]))
        mem.get_style_context().add_class("p-mem")
        mem.set_width_chars(7)
        mem.set_xalign(1.0)
        row.pack_start(mem, False, False, 0)

        pid = item["pid"]
        stop_tip = (f"Parar serviço {unit[0]}" if unit else "Parar processo (SIGTERM)")
        b_stop = ActionButton("■", "stop", stop_tip, lambda: self._run_action(stop_process, pid))
        b_kill = ActionButton("☠", "kill", "Matar processo (SIGKILL)",
                              lambda: self._run_action(kill_process, pid))
        for b in (b_stop, b_kill):
            b.on_arm = lambda kind, n=item["name"]: self._show_toast(
                f"Clique de novo para {'matar' if kind == 'kill' else 'parar'} {n}")
            b.set_valign(Gtk.Align.CENTER)
        if is_protected(pid):
            for b in (b_stop, b_kill):
                b.set_sensitive(False)
                b.set_tooltip_text("Protegido: derrubaria a sessão gráfica")
        # Ordem pedida: caveira e, ao lado dela, o stop.
        row.pack_start(b_kill, False, False, 0)
        row.pack_start(b_stop, False, False, 0)
        row.action_buttons = (b_stop, b_kill)
        return row

    def _run_action(self, fn, pid):
        self._show_toast("Executando…")

        def work():
            ok, msg = fn(pid)
            GLib.idle_add(self._after_action, msg)

        threading.Thread(target=work, daemon=True).start()

    def _after_action(self, msg):
        self._show_toast(msg)
        GLib.timeout_add(400, lambda: self._tick_procs(force=True) and False)
        return False

    def _show_toast(self, msg):
        self.toast.set_text(msg)
        if self._toast_id:
            GLib.source_remove(self._toast_id)
        self._toast_id = GLib.timeout_add(4000, self._clear_toast)

    def _clear_toast(self):
        self._toast_id = None
        self.toast.set_text("")
        return False


class App(Gtk.Application):
    def __init__(self):
        super().__init__(application_id="local.stats.Overlay")
        self.win = None

    def do_activate(self):
        if self.win is None:
            self.win = Overlay(self)
        self.win.present()


def main():
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    App().run(None)


if __name__ == "__main__":
    main()
