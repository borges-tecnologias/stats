# Stats Overlay

Monitor flutuante, translúcido e discreto para Ubuntu 26.04 (GNOME). Fica sempre
acima das outras janelas e mostra **CPU**, **RAM**, **GPU** e **VRAM**. Pelo botão
de 3 pontos (•••) você abre a lista de processos da GPU e do sistema, e pode
**parar (■)** ou **matar (☠)** qualquer um deles.

```
┌──────────────────────────────────────────────────────────────────────┐
│ CPU 23%  │  RAM 11.8G / 46.0G │  GPU 12% 38° │  VRAM 14.8G / 15.9G   │ •••
│ ▬▬──── │  ▬▬▬▬──────────  │  ▬▬▬───────│  ▬▬▬▬▬▬▬▬▬▬▬── │
└──────────────────────────────────────────────────────────────────────┘
```

> **Windows 11:** há uma versão em Rust na pasta [`windows/`](windows/README.md).
> O restante deste arquivo trata da versão para Ubuntu.

## Requisitos

- Ubuntu 26.04 com GNOME (Wayland ou X11)
- Python 3, `python3-gi`, `gir1.2-gtk-3.0`, `python3-gi-cairo`, `python3-psutil`
  (o `install.sh` instala o que faltar)
- GPU NVIDIA com `nvidia-smi` (driver proprietário). Em GPUs AMD há suporte
  básico via sysfs (uso e VRAM, sem lista de processos).

## Instalação

### Pelo pacote .deb (recomendado)

```bash
sudo apt install ./dist/Stats-build.02-linux-amd64.deb   # a partir de ~/Documentos/Projetos/stats
sudo apt remove stats-overlay                            # desinstalar
```

O pacote instala o comando `stats-overlay`, o atalho "Stats Overlay" no menu de
aplicativos e o início automático com a sessão (`/etc/xdg/autostart`). As
dependências são resolvidas pelo apt.

### Direto do código

```bash
cd ~/Documentos/Projetos/stats/stats-source
./install.sh          # cria o atalho no menu e o início automático
./install.sh --remove # desfaz
```

Ou rode direto: `python3 stats_overlay.py`

## Uso

| Ação | Como |
|---|---|
| Mover a pílula | Arraste com o botão esquerdo (a posição fica salva) |
| Abrir/fechar processos | Clique em **•••**, dê dois cliques na pílula ou pressione `Esc` para fechar |
| Trocar a lista | Abas **GPU** e **Processos** |
| Matar processo | **☠**: envia `SIGKILL` (encerramento imediato) |
| Parar processo/serviço | **■**: se o processo pertence a um serviço systemd, roda `systemctl stop <serviço>`; senão envia `SIGTERM` (encerramento limpo) |
| Opacidade / Sair | Botão direito na pílula |

**Confirmação:** ☠ e ■ pedem dois cliques. O primeiro arma o botão (ele fica
colorido por 3 s) e o segundo executa, para evitar acidentes.

**Permissões:** nos processos de outros usuários e nos serviços do sistema, o
GNOME pede sua senha (via `pkexec`).

**Processos protegidos:** `gnome-shell`, `Xwayland`, `systemd`, `pipewire` e
outros essenciais ficam com os botões desabilitados, porque matar qualquer um
deles derruba a sessão gráfica.

## Como funciona

- Interface em GTK 3, rodando via XWayland (`GDK_BACKEND=x11`). No Wayland
  nativo o GNOME não deixa uma janela comum ficar "sempre no topo" nem escolher
  a própria posição; pelo XWayland as duas coisas funcionam.
- A GPU é lida com `nvidia-smi` a cada 1,5 s; a lista de processos da GPU vem de
  `nvidia-smi -q -x` (inclui os tipos C = compute e G = gráfico).
- CPU (média de todos os núcleos), RAM e processos do sistema vêm do `psutil` (top 25 por memória).
- As leituras rodam em threads, então a interface não trava.
- As configurações ficam em `~/.config/stats-overlay/config.json`.

## Arquivos

| Arquivo | Função |
|---|---|
| `stats_overlay.py` | O aplicativo |
| `install.sh` | Instala/remove o atalho e o início automático |
| `build-deb.sh` | Gera `../dist/Stats-build.<NN>-linux-amd64.deb` |
| `packaging/stats-overlay.svg` | Ícone do aplicativo |
| `backup.sh` | Gera `../backup/stats-<versão>.build.<NN>.tar.gz` |
| `CHANGELOG.md` | Histórico de versões |

## Gerar o pacote .deb

```bash
./build-deb.sh
```

Gera `/home/israelborges/Documentos/Projetos/stats/dist/Stats-build.<NN>-linux-amd64.deb`.
O `<NN>` sobe sozinho a cada execução (`01`, `02`, …). Dentro do pacote, a versão
fica como `<VERSION>+build<NN>` (ex.: `1.0.0+build02`), para o apt reconhecer
atualizações.

## Backup

A cada alteração, rode `./backup.sh`. Ele compacta a pasta `stats-source/` em:

```
/home/israelborges/Documentos/Projetos/stats/backup/stats-<versão>.build.<NN>.tar.gz
```

- `<versão>` é o MAJOR.MINOR de `VERSION` em `stats_overlay.py` (ex.: `1.0`).
- `<NN>` é o número do build, que sobe sozinho dentro da mesma versão (`01`, `02`, …)
  e recomeça em `01` quando a versão muda.

Exemplo: `stats-1.0.build.0.tar.gz`, `stats-1.0.build.02.tar.gz`, `stats-1.1.build.03.tar.gz`.

Para restaurar: `tar -xzf stats-1.0.build.02.tar.gz` (extrai a pasta `stats-source/`).
# stats
